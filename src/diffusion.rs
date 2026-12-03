//! Radial diffusion on an explicit temperature history, with an absorbing rim.

pub(crate) mod garnet;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
};

const GAS: f64 = 8.314_462_618_153_24;
const SECONDS_PER_MYR: f64 = 31_557_600.0 * 1e6;
pub(crate) const CLOSURE: &str = "dodson-closure/v1";
pub(crate) const DIFFUSION: &str = "radial-thermochronology-cn/v1";

#[derive(Clone, Copy)]
enum Geometry {
    Sphere,
    Cylinder,
}

impl Geometry {
    fn read(request: &Value) -> Result<Self, String> {
        match request
            .get("geometry")
            .and_then(Value::text)
            .unwrap_or("sphere")
        {
            "sphere" => Ok(Self::Sphere),
            "cylinder" => Ok(Self::Cylinder),
            _ => Err("Use sphere or cylinder geometry.".into()),
        }
    }

    fn dimensions(self) -> i32 {
        if matches!(self, Self::Sphere) { 3 } else { 2 }
    }
    fn dodson(self) -> f64 {
        if matches!(self, Self::Sphere) {
            55.0
        } else {
            27.0
        }
    }
}

struct Kinetics {
    d0: f64,
    activation: f64,
    source: Value,
}

impl Kinetics {
    fn read(input: &Value) -> Result<Self, String> {
        if let Some(preset) = input.get("preset") {
            let name = preset.text().ok_or("Use a named diffusion preset.")?;
            let (mineral, species, d0, activation, citation, errors) = match name {
                "durango-apatite-he" => (
                    "Durango fluorapatite",
                    "4He",
                    0.00316227766016838,
                    138072.0,
                    "https://doi.org/10.1029/1999JB900348",
                    "Ea ±0.5 kcal/mol. log10(D0 in cm²/s) ±0.6.",
                ),
                "reiners-zircon-he" => (
                    "zircon",
                    "4He",
                    4.6e-5,
                    169000.0,
                    "https://doi.org/10.1016/j.gca.2003.08.012",
                    "Ea ±3.8 kJ/mol. D0 +0.87/−0.30 cm²/s.",
                ),
                "muscovite-ar-10kbar" => (
                    "muscovite, controlled at 10 kbar",
                    "40Ar",
                    2.3e-4,
                    263592.0,
                    "https://doi.org/10.1016/j.gca.2008.09.038",
                    "Ea ±7 kcal/mol. D0 +70/−2.2 cm²/s.",
                ),
                "cooma-biotite-ar" => (
                    "Cooma biotite",
                    "40Ar",
                    7.7e-6,
                    196648.0,
                    "https://doi.org/10.1016/0016-7037(85)90246-7",
                    "Ea ±2 kcal/mol. D0 +0.21/−0.06 cm²/s.",
                ),
                "harrison-hornblende-ar" => (
                    "hornblende, combined experimental and contact-aureole fit",
                    "40Ar",
                    2.4e-6,
                    64.1 * 4184.0,
                    "https://doi.org/10.1007/BF00398927",
                    "Ea ±1.7 kcal/mol. D0 +0.053/−0.011 cm²/s. The reference closure control uses an 80 µm spherical effective radius. The isothermal experiments span 750–900 °C.",
                ),
                "grove-fe-biotite-ar" => (
                    "Fe-rich Fe-mica biotite, Figure 4a",
                    "40Ar",
                    exp(-0.91) * 1e-4,
                    50.5 * 4184.0,
                    "https://doi.org/10.2138/am-1996-7-816",
                    "Ea ±2.2 kcal/mol. ln(D0 in cm²/s) ±1.2. The infinite-cylinder fit uses effective radii from 56 to 154 µm.",
                ),
                _ => return Err(format!("Unknown radial diffusion preset {name}.")),
            };
            fields(input, "preset kinetics", &["preset"])?;
            Ok(Self {
                d0,
                activation,
                source: Value::object([
                    ("preset", name.into()),
                    ("mineral", mineral.into()),
                    ("species", species.into()),
                    ("citation_url", citation.into()),
                    ("reported_uncertainty", errors.into()),
                ]),
            })
        } else {
            fields(
                input,
                "measured kinetics",
                &["d0_m2_s", "activation_j_mol", "source"],
            )?;
            Ok(Self {
                d0: bounded(input, "d0_m2_s", 1e-30, 100.0)?,
                activation: bounded(input, "activation_j_mol", 0.0, 1e6)?,
                source: label(input, "source")?.into(),
            })
        }
    }

    fn diffusivity(&self, temperature_k: f64) -> f64 {
        self.d0 * exp(-self.activation / (GAS * temperature_k))
    }

    fn metadata(&self) -> Value {
        Value::object([
            ("source", self.source.clone()),
            ("d0_m2_s", self.d0.into()),
            ("activation_j_mol", self.activation.into()),
        ])
    }
}

fn dodson(kinetics: &Kinetics, geometry: Geometry, radius_m: f64, rate_k_myr: f64) -> Option<f64> {
    // E/RT = ln(A R T² D0 / (a² E |dT/dt|)).
    if kinetics.activation <= 0.0 {
        return None;
    }
    let factor = geometry.dodson() * GAS * kinetics.d0 * SECONDS_PER_MYR
        / (radius_m * radius_m * kinetics.activation * rate_k_myr);
    let f = |t: f64| kinetics.activation / (GAS * t) - ln(factor * t * t);
    let (mut lo, mut hi) = (1.0, 5000.0);
    if f(lo) < 0.0 || f(hi) > 0.0 {
        return None;
    }
    for _ in 0..64 {
        let mid = (lo + hi) * 0.5;
        if f(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((lo + hi) * 0.5)
}

/// Computes Dodson closure temperature in Celsius directly without allocating a JSON receipt.
pub(crate) fn dodson_closure_c(
    kinetics: &Value,
    geometry_name: &str,
    radius_um: f64,
    cooling_rate_k_myr: f64,
) -> Result<f64, String> {
    let k = Kinetics::read(kinetics)?;
    let geometry = match geometry_name {
        "sphere" => Geometry::Sphere,
        "cylinder" => Geometry::Cylinder,
        _ => return Err("Use sphere or cylinder geometry.".into()),
    };
    if !radius_um.is_finite() || !(0.1..=20_000.0).contains(&radius_um) {
        return Err("radius_um must be in 0.1..=20000.".into());
    }
    if !cooling_rate_k_myr.is_finite() || !(1e-6..=100_000.0).contains(&cooling_rate_k_myr) {
        return Err("cooling_rate_k_myr must be in 1e-6..=100000.".into());
    }
    let tc = dodson(&k, geometry, radius_um * 1e-6, cooling_rate_k_myr)
        .ok_or("The Dodson root is outside the modeled temperature bracket.")?;
    Ok(tc - 273.15)
}

pub(crate) fn closure(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "closure temperature",
        &["kinetics", "geometry", "radius_um", "cooling_rate_k_myr"],
    )?;
    let k = Kinetics::read(field(request, "kinetics")?)?;
    let geometry = Geometry::read(request)?;
    let radius = bounded(request, "radius_um", 0.1, 20_000.0)? * 1e-6;
    let rate = bounded(request, "cooling_rate_k_myr", 1e-6, 100_000.0)?;
    let tc = dodson(&k, geometry, radius, rate)
        .ok_or("The Dodson root is outside the modeled temperature bracket.")?;
    let sensitivity =
        |r, q| dodson(&k, geometry, r, q).map_or(Value::Null, |t| (t - 273.15).into());
    Ok(receipt(
        CLOSURE,
        request,
        Value::object([
            ("temperature_c", (tc - 273.15).into()),
            ("kinetics", k.metadata()),
            ("geometry_factor", geometry.dodson().into()),
            ("half_radius_temperature_c", sensitivity(radius * 0.5, rate)),
            (
                "double_radius_temperature_c",
                sensitivity(radius * 2.0, rate),
            ),
            ("half_rate_temperature_c", sensitivity(radius, rate * 0.5)),
            ("double_rate_temperature_c", sensitivity(radius, rate * 2.0)),
            ("citation_url", "https://doi.org/10.1007/BF00373790".into()),
        ]),
    ))
}

struct Grid {
    coefficients: Vec<[f64; 2]>,
    weights: Vec<f64>,
    dx: f64,
}

impl Grid {
    fn new(n: usize, geometry: Geometry) -> Self {
        let dx = 1.0 / n as f64;
        let dimension = geometry.dimensions();
        let exponent = dimension - 1;
        let mut weights = Vec::with_capacity(n + 1);
        let mut coefficients = Vec::with_capacity(n);
        for i in 0..=n {
            let radius = i as f64 * dx;
            let a = (radius - dx * 0.5).max(0.0);
            let b = (radius + dx * 0.5).min(1.0);
            let weight = b.powi(dimension) - a.powi(dimension);
            weights.push(weight);
            if i < n {
                let scale = f64::from(dimension) / (dx * weight);
                coefficients.push([
                    if i == 0 {
                        0.0
                    } else {
                        a.powi(exponent) * scale
                    },
                    b.powi(exponent) * scale,
                ]);
            }
        }
        Self {
            coefficients,
            weights,
            dx,
        }
    }

    fn bulk(&self, concentration: &[f64]) -> f64 {
        self.weights
            .iter()
            .zip(concentration)
            .map(|(w, c)| w * c)
            .sum()
    }

    fn step(
        &self,
        concentration: &mut [f64],
        source: &[f64],
        fourier: f64,
        dt: f64,
        theta: f64,
        scratch: &mut [(f64, f64)],
    ) {
        for (i, &[a, b]) in self.coefficients.iter().enumerate() {
            let left = concentration[i.saturating_sub(1)];
            let current = concentration[i];
            let right = concentration[i + 1];
            let explicit = a * (left - current) + b * (right - current);
            let rhs = current + (1.0 - theta) * fourier * explicit + dt * source[i];
            let lo = -theta * fourier * a;
            let hi = -theta * fourier * b;
            let diagonal = 1.0 - lo - hi;
            let (prior_hi, prior_rhs) = if i == 0 { (0.0, 0.0) } else { scratch[i - 1] };
            let inverse = 1.0 / (diagonal - lo * prior_hi);
            scratch[i] = (hi * inverse, (rhs - lo * prior_rhs) * inverse);
        }
        for (i, &(coefficient, rhs)) in scratch.iter().enumerate().rev() {
            concentration[i] = rhs - coefficient * concentration[i + 1];
        }
    }
}

pub(crate) fn trajectory(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "radial diffusion",
        &[
            "kinetics",
            "geometry",
            "radius_um",
            "radial_cells",
            "steps_per_interval",
            "history",
            "mode",
            "initial_fraction",
            "alpha_stopping_um",
        ],
    )?;
    let kinetics = Kinetics::read(field(request, "kinetics")?)?;
    let geometry = Geometry::read(request)?;
    let radius = bounded(request, "radius_um", 0.1, 20_000.0)? * 1e-6;
    let n = count(request, "radial_cells", 8, 512)?;
    let segment_steps = count(request, "steps_per_interval", 1, 4096)?;
    let is_growth = match label(request, "mode")? {
        "daughter-growth" => true,
        "retention" => false,
        _ => return Err("Choose daughter-growth or retention mode.".into()),
    };
    let stop = request
        .get("alpha_stopping_um")
        .map(|_| bounded(request, "alpha_stopping_um", 0.01, radius * 1e6))
        .transpose()?
        .unwrap_or(0.0)
        * 1e-6
        / radius;
    if stop > 0.0 && (!is_growth || !matches!(geometry, Geometry::Sphere)) {
        return Err("Alpha ejection requires spherical daughter-growth mode.".into());
    }
    let initial = if is_growth {
        0.0
    } else {
        bounded(request, "initial_fraction", 0.0, 1.0)?
    };
    let mut history = Vec::new();
    for row in list(
        field(request, "history")?,
        "time–temperature history",
        2,
        1024,
    )? {
        fields(row, "thermal history node", &["time_myr", "temperature_c"])?;
        let time = bounded(row, "time_myr", 0.0, 4600.0)?;
        if history.last().is_some_and(|&(prior, _)| prior >= time) {
            return Err("Use strictly increasing history times in Myr.".into());
        }
        history.push((
            time,
            bounded(row, "temperature_c", -150.0, 1800.0)? + 273.15,
        ));
    }
    if n * segment_steps * (history.len() - 1) > 12_000_000 {
        return Err(
            "Reduce the requested radial or temporal grid to at most 12 million cell updates."
                .into(),
        );
    }
    let grid = Grid::new(n, geometry);
    let local_source: Vec<_> = (0..n)
        .map(|i| {
            if !is_growth {
                return 0.0;
            }
            let r = i as f64 * grid.dx;
            if stop == 0.0 || r + stop <= 1.0 {
                1.0
            } else {
                (0.5 + (1.0 - r * r - stop * stop) / (4.0 * r * stop)).clamp(0.0, 1.0)
            }
        })
        .collect();
    let mut concentration = vec![initial; n + 1];
    concentration[n] = 0.0;
    let mut scratch = vec![(0.0, 0.0); n];
    let mut smoothing = 0;
    for pair in history.windows(2) {
        let [(t0, temp0), (t1, temp1)] = [pair[0], pair[1]];
        let dt = (t1 - t0) / segment_steps as f64;
        for step in 0..segment_steps {
            let midpoint = (step as f64 + 0.5) / segment_steps as f64;
            let temperature = temp0 + (temp1 - temp0) * midpoint;
            let fourier =
                kinetics.diffusivity(temperature) * dt * SECONDS_PER_MYR / (radius * radius);
            if fourier / grid.dx.powi(2) > 0.3 {
                smoothing += 1;
                for _ in 0..2 {
                    grid.step(
                        &mut concentration,
                        &local_source,
                        fourier * 0.5,
                        dt * 0.5,
                        1.0,
                        &mut scratch,
                    );
                }
            } else {
                grid.step(
                    &mut concentration,
                    &local_source,
                    fourier,
                    dt,
                    0.5,
                    &mut scratch,
                );
            }
        }
    }
    let elapsed = history[history.len() - 1].0 - history[0].0;
    let uncorrected = grid.bulk(&concentration);
    let ideal_fraction = 1.0 - 0.75 * stop + stop.powi(3) / 16.0;
    let profile = concentration
        .into_iter()
        .enumerate()
        .map(|(i, value)| {
            Value::object([
                ("radius_um", (i as f64 * grid.dx * radius * 1e6).into()),
                ("concentration", value.into()),
            ])
        })
        .collect();
    Ok(receipt(DIFFUSION, request, Value::object([
        ("elapsed_myr", elapsed.into()), ("kinetics", kinetics.metadata()),
        ("bulk_radial_integral", uncorrected.into()),
        ("alpha_ejection_retained_fraction", ideal_fraction.into()),
        ("equivalent_growth_age_ma", if is_growth { (uncorrected / ideal_fraction).into() } else { Value::Null }),
        ("fraction_of_no_diffusion_inventory", if is_growth { (uncorrected / (elapsed * ideal_fraction)).into() }
            else if initial > 0.0 { (uncorrected / initial).into() } else { Value::Null }),
        ("profile", Value::Array(profile)),
        ("concentration_unit", if is_growth { "Myr equivalent at unit production rate" } else { "fraction of initial reference concentration" }.into()),
        ("stiff_intervals_using_backward_euler_halves", f64::from(smoothing).into()),
        ("scope", "Absorbing rim, linearly interpolated temperature and midpoint diffusivity. Daughter growth uses a constant normalized production rate. Reported equivalent ages exclude parent decay and thermal changes before the supplied history.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_cn_converges_to_the_fourier_solution() {
        let final_time = 0.047;
        let expected = 6.0 / std::f64::consts::PI.powi(2)
            * (1..=40)
                .map(|k| {
                    let k2 = f64::from(k * k);
                    (-k2 * std::f64::consts::PI.powi(2) * final_time).exp() / k2
                })
                .sum::<f64>();
        let solve = |n: usize| {
            let grid = Grid::new(n, Geometry::Sphere);
            let mut profile = vec![1.0; n + 1];
            profile[n] = 0.0;
            let source = vec![0.0; n];
            let mut scratch = vec![(0.0, 0.0); n];
            let count = n * n / 4;
            for _ in 0..count {
                grid.step(
                    &mut profile,
                    &source,
                    final_time / count as f64,
                    0.0,
                    0.5,
                    &mut scratch,
                );
            }
            (grid.bulk(&profile) - expected).abs()
        };
        let low = solve(32);
        let high = solve(64);
        assert!(high < 1e-4 && low / high > 3.7, "{low} {high}");
    }

    #[test]
    fn dodson_recovers_an_independently_parameterized_cooling_rate() {
        let expected = 630.0;
        let radius = 50e-6;
        let k = Kinetics {
            d0: 2e-6,
            activation: 115_000.0,
            source: "Synthetic check".into(),
        };
        let e_rt = k.activation / (GAS * expected);
        let rate = 55.0 * GAS * expected * expected * k.d0 * (-e_rt).exp() * SECONDS_PER_MYR
            / (radius * radius * k.activation);
        let result = dodson(&k, Geometry::Sphere, radius, rate).unwrap();
        assert!((result - expected).abs() < 1e-10, "{result}");
    }

    #[test]
    fn hornblende_matches_published_cooling_rate_endpoints() {
        let input = Value::object([("preset", "harrison-hornblende-ar".into())]);
        let kinetics = Kinetics::read(&input).unwrap();
        for (cooling_rate, published_celsius) in [(5.0, 490.0), (500.0, 578.0)] {
            let kelvin = dodson(&kinetics, Geometry::Sphere, 80e-6, cooling_rate).unwrap();
            assert!((kelvin - 273.15 - published_celsius).abs() < 2.0);
        }
    }
}
