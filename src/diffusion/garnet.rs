//! Closed Fe–Mg interdiffusion and isothermal residence in Mn-poor garnet.

use super::{GAS, Geometry, SECONDS_PER_MYR};
use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
};

pub(crate) const FORMAT: &str = "palikoi-garnet-fe-mg-residence/1";
const CITATION: &str = "https://doi.org/10.1007/s004100050386";
const PRESSURE_CITATION: &str = "https://doi.org/10.1007/BF00296579";

struct Tracer {
    preexponential: f64,
    preexponential_error: f64,
    activation_cal: f64,
    activation_error_cal: f64,
    volume_cm3: f64,
    volume_error_cm3: f64,
}

const IRON: Tracer = Tracer {
    preexponential: 3.50e-9,
    preexponential_error: 2.30e-9,
    activation_cal: 65_532.0,
    activation_error_cal: 10_111.0,
    volume_cm3: 5.6,
    volume_error_cm3: 2.9,
};
const MAGNESIUM: Tracer = Tracer {
    preexponential: 4.66e-9,
    preexponential_error: 2.48e-9,
    activation_cal: 60_760.0,
    activation_error_cal: 8_257.0,
    volume_cm3: 5.3,
    volume_error_cm3: 3.0,
};

impl Tracer {
    fn at(&self, pressure_gpa: f64, kelvin: f64) -> f64 {
        let activation =
            4.184 * self.activation_cal + 1000.0 * (pressure_gpa - 0.0001) * self.volume_cm3;
        self.preexponential * exp(-activation / (GAS * kelvin))
    }

    fn describe(&self, diffusivity: f64) -> Value {
        Value::object([
            ("diffusivity_m2_s", diffusivity.into()),
            ("preexponential_m2_s", self.preexponential.into()),
            (
                "reported_preexponential_error_m2_s",
                self.preexponential_error.into(),
            ),
            (
                "activation_j_mol_at_1_bar",
                (self.activation_cal * 4.184).into(),
            ),
            (
                "reported_activation_error_j_mol",
                (self.activation_error_cal * 4.184).into(),
            ),
            (
                "graphite_buffer_effective_activation_volume_cm3_mol",
                self.volume_cm3.into(),
            ),
            (
                "reported_activation_volume_error_cm3_mol",
                self.volume_error_cm3.into(),
            ),
        ])
    }
}

struct Grain {
    initial: Vec<f64>,
    shell_volume: Vec<f64>,
    faces: Vec<f64>,
    iron: f64,
    magnesium: f64,
    radius_m: f64,
    steps: usize,
}

impl Grain {
    fn evolve(&self, duration: f64) -> Vec<f64> {
        let n = self.initial.len();
        let dx = self.radius_m / n as f64;
        let dt_dx2 = duration * SECONDS_PER_MYR / self.steps as f64 / dx.powi(2);
        let mut profile = self.initial.clone();
        let mut rhs = vec![(0.0, 0.0); n];
        for _ in 0..self.steps {
            let mut left = 0.0;
            for i in 0..n {
                let right = if i + 1 < n {
                    let fe_fraction = 0.5 * (profile[i] + profile[i + 1]);
                    let chemical = (1.0 - fe_fraction) * self.iron + fe_fraction * self.magnesium;
                    dt_dx2 * self.faces[i] * chemical
                } else {
                    0.0
                };
                let lo = left / self.shell_volume[i];
                let hi = right / self.shell_volume[i];
                let (prior_hi, prior_rhs) = if i == 0 { (0.0, 0.0) } else { rhs[i - 1] };
                let pivot = 1.0 + hi + lo * (1.0 - prior_hi);
                rhs[i] = (hi / pivot, (profile[i] + lo * prior_rhs) / pivot);
                left = right;
            }
            let mut next = 0.0;
            for (current, (upper, value)) in profile.iter_mut().zip(&rhs).rev() {
                next = upper * next + value;
                *current = next;
            }
        }
        profile
    }

    fn average(&self, profile: &[f64]) -> f64 {
        profile
            .iter()
            .zip(&self.shell_volume)
            .map(|(x, v)| x * v)
            .sum::<f64>()
            / self.shell_volume.iter().sum::<f64>()
    }
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "garnet geospeedometry",
        &[
            "source",
            "geometry",
            "radius_um",
            "temperature_c",
            "pressure_gpa",
            "integration_steps",
            "duration_myr",
            "maximum_duration_myr",
            "profile",
        ],
    )?;
    label(request, "source")?;
    let geometry = Geometry::read(request)?;
    let temperature = bounded(request, "temperature_c", 350.0, 1650.0)?;
    let pressure = bounded(request, "pressure_gpa", 0.0001, 8.0)?;
    let steps = count(request, "integration_steps", 8, 4096)?;
    let radius = bounded(request, "radius_um", 1.0, 50_000.0)?;
    let rows = list(
        field(request, "profile")?,
        "uniform radial cell centers",
        8,
        256,
    )?;
    let n = rows.len();
    let mut initial = Vec::new();
    let mut observed = Vec::new();
    for row in rows {
        fields(
            row,
            "garnet composition",
            &["initial_fe_fraction", "observed_fe_fraction", "sigma"],
        )?;
        initial.push(bounded(row, "initial_fe_fraction", 0.0, 1.0)?);
        observed.push(match row.get("observed_fe_fraction") {
            Some(_) => Some((
                bounded(row, "observed_fe_fraction", 0.0, 1.0)?,
                bounded(row, "sigma", 1e-6, 1.0)?,
            )),
            None => None,
        });
    }
    let dimensions = geometry.dimensions();
    let shell_volume = (0..n)
        .map(|i| {
            let outer = (i + 1) as f64;
            (outer.powi(dimensions) - (outer - 1.0).powi(dimensions)) / f64::from(dimensions)
        })
        .collect();
    let faces = (1..=n).map(|i| (i as f64).powi(dimensions - 1)).collect();
    let iron = IRON.at(pressure, temperature + 273.15);
    let magnesium = MAGNESIUM.at(pressure, temperature + 273.15);
    let grain = Grain {
        initial,
        shell_volume,
        faces,
        iron,
        magnesium,
        radius_m: radius * 1e-6,
        steps,
    };
    let score = |profile: &[f64]| {
        profile
            .iter()
            .zip(&observed)
            .filter_map(|(&y, row)| row.map(|(x, sigma)| ((y - x) / sigma).powi(2)))
            .sum::<f64>()
    };
    let fitted = request.get("maximum_duration_myr").is_some();
    if fitted && request.get("duration_myr").is_some() {
        return Err("Supply a known duration or an inversion upper bound.".into());
    }
    let (duration, at_upper_bound) = if fitted {
        if observed.iter().flatten().count() < 3 || n * steps * 52 > 9_000_000 {
            return Err(
                "Fit at least three measured cells using at most nine million updates.".into(),
            );
        }
        let upper = bounded(request, "maximum_duration_myr", 1e-9, 2500.0)?;
        let min_log = ln(upper) - 24.0;
        let mut lo = min_log;
        let mut hi = ln(upper);
        let evaluate = |log_t| score(&grain.evolve(exp(log_t)));
        let mut left = hi - (hi - lo) * 0.6180339887498949;
        let mut right = lo + (hi - lo) * 0.6180339887498949;
        let (mut left_err, mut right_err) = (evaluate(left), evaluate(right));
        for _ in 0..46 {
            if left_err < right_err {
                hi = right;
                (right, right_err) = (left, left_err);
                left = hi - (hi - lo) * 0.6180339887498949;
                left_err = evaluate(left);
            } else {
                lo = left;
                (left, left_err) = (right, right_err);
                right = lo + (hi - lo) * 0.6180339887498949;
                right_err = evaluate(right);
            }
        }
        let interior = exp(0.5 * (lo + hi));
        let best = [
            (interior, score(&grain.evolve(interior))),
            (0.0, score(&grain.initial)),
            (upper, score(&grain.evolve(upper))),
        ]
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("three durations");
        (best.0, best.0 >= 0.999 * upper)
    } else {
        (bounded(request, "duration_myr", 0.0, 2500.0)?, false)
    };
    let final_state = grain.evolve(duration);
    let profile = final_state
        .iter()
        .zip(&observed)
        .enumerate()
        .map(|(i, (&value, row))| {
            Value::object([
                ("radius_um", (radius * (i as f64 + 0.5) / n as f64).into()),
                ("fe_fraction", value.into()),
                (
                    "residual_fe_fraction",
                    row.map_or(Value::Null, |(observed, _)| (value - observed).into()),
                ),
            ])
        })
        .collect();
    Ok(receipt(FORMAT, request, Value::object([
        ("duration_myr", duration.into()),
        ("fitted", Value::Bool(fitted)),
        ("duration_at_upper_bound", Value::Bool(at_upper_bound)),
        ("measurement_chi_square", if observed.iter().any(Option::is_some) { score(&final_state).into() } else { Value::Null }),
        ("mean_fe_fraction_residual", (grain.average(&final_state)-grain.average(&grain.initial)).into()),
        ("profile", Value::Array(profile)),
        ("fe_tracer", IRON.describe(iron)),
        ("mg_tracer", MAGNESIUM.describe(magnesium)),
        ("inside_experimental_pt_range", Value::Bool((1057.0..=1400.0).contains(&temperature) && (2.2..=4.0).contains(&pressure))),
        ("citation", CITATION.into()),
        ("activation_volume_basis", PRESSURE_CITATION.into()),
        ("scope", "Closed Mn-poor binary Fe–Mg with ideal Darken mixing, graphite-buffer tracer parameters and an explicitly specified initial profile. Residence is isothermal. Measured parameter uncertainties are reported individually.".into()),
    ])))
}
