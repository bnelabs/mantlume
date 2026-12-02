//! Standard-state Gibbs energies and calibrated mineral activity–composition relations.

use crate::experiment::{field, label, list, number};
use crate::json::{self, Value};
use std::sync::OnceLock;

pub(super) const OXIDES: [&str; 11] = [
    "SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O",
];
pub(super) const MOLAR_MASS: [f64; 11] = [
    60.0843, 101.9613, 56.0774, 40.3044, 71.844, 94.1960, 61.9789, 79.8658, 15.999, 70.9374,
    18.01528,
];
pub(super) const OXYGEN: usize = 8;
pub(super) const N: usize = OXIDES.len();
const MAX_ENDMEMBERS: usize = 8;
const R_KJ: f64 = 0.0083144;

pub(super) type Composition = [f64; N];
pub(super) type Proportions = [f64; MAX_ENDMEMBERS];

pub(super) fn dot<const N: usize>(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

struct Site {
    numerator: Proportions,
    denominator: Proportions,
    exponents: Proportions,
}

pub(super) struct Phase {
    pub code: String,
    pub endmembers: Vec<String>,
    mass: [Composition; MAX_ENDMEMBERS],
    volumes: Proportions,
    constraint: Vec<Proportions>,
    pub vertices: Vec<Proportions>,
    sites: Vec<Site>,
    log_reference: Proportions,
    interactions: Vec<(usize, usize, [f64; 3])>,
    gibbs: Vec<Vec<Vec<f64>>>,
}

pub(super) struct Calibration {
    pub pressure_breaks: Vec<f64>,
    pub temperature_breaks: Vec<f64>,
    order: [usize; 2],
    pub phases: Vec<Phase>,
    pub provenance: Value,
}

fn array(input: &Value) -> Result<&[Value], String> {
    list(input, "thermodynamic data", 0, 10000)
}

fn finite(input: &Value) -> Result<f64, String> {
    input
        .number()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "Invalid thermodynamic coefficient.".into())
}

fn vector(input: &Value, size: usize) -> Result<Proportions, String> {
    let values = list(input, "endmember coefficients", size, size)?;
    let mut v = [0.0; MAX_ENDMEMBERS];
    for (value, dst) in values.iter().zip(&mut v) {
        *dst = finite(value)?;
    }
    Ok(v)
}

impl Phase {
    fn read(code: &str, value: &Value, panels: usize, order: usize) -> Result<Self, String> {
        let formulas = list(field(value, "formulas")?, "endmembers", 1, MAX_ENDMEMBERS)?;
        let n = formulas.len();
        let endmembers = list(field(value, "codes")?, "endmember names", n, n)?
            .iter()
            .map(|name| {
                name.text()
                    .map(str::to_owned)
                    .ok_or("Invalid endmember name.")
            })
            .collect::<Result<_, _>>()?;
        let mut mass = [[0.0; N]; MAX_ENDMEMBERS];
        for (formula, dst) in formulas.iter().zip(&mut mass) {
            for (i, entry) in list(formula, "oxide coefficients", N, N)?
                .iter()
                .enumerate()
            {
                dst[i] = finite(entry)? * MOLAR_MASS[i] / 1000.0;
            }
        }
        let volumes = vector(field(value, "volumes")?, n)?;
        let entries = n * (n - 1) / 2;
        let mut interaction = list(
            field(value, "interaction_kj")?,
            "interactions",
            entries,
            entries,
        )?
        .iter();
        let mut interactions = Vec::with_capacity(entries);
        for i in 0..n {
            for j in i + 1..n {
                let data = list(
                    interaction.next().expect("verified interactions"),
                    "interaction",
                    3,
                    3,
                )?;
                let [a, p, t] = [finite(&data[0])?, finite(&data[1])?, finite(&data[2])?];
                let factor = 2.0 * volumes[i] * volumes[j] / (volumes[i] + volumes[j]);
                interactions.push((i, j, [a * factor, p * factor, t * factor]));
            }
        }
        let vectors = |key| -> Result<Vec<_>, String> {
            array(field(value, key)?)?
                .iter()
                .map(|row| vector(row, n))
                .collect()
        };
        let sites = array(field(value, "sites")?)?
            .iter()
            .map(|site| {
                Ok(Site {
                    numerator: vector(field(site, "numerator")?, n)?,
                    denominator: vector(field(site, "denominator")?, n)?,
                    exponents: vector(field(site, "exponents")?, n)?,
                })
            })
            .collect::<Result<_, String>>()?;
        let gibbs = list(
            field(value, "gibbs_kj")?,
            "Gibbs coefficient panels",
            panels,
            panels,
        )?
        .iter()
        .map(|panel| {
            list(panel, "Gibbs endmembers", n, n)?
                .iter()
                .map(|row| {
                    list(row, "Gibbs polynomial", order, order)?
                        .iter()
                        .map(finite)
                        .collect()
                })
                .collect()
        })
        .collect::<Result<_, String>>()?;
        let vertices = vectors("vertices")?;
        if vertices.is_empty() {
            return Err(format!("No compositions in calibrated phase {code}."));
        }
        Ok(Self {
            code: code.to_owned(),
            endmembers,
            mass,
            volumes,
            constraint: vectors("constraints")?,
            vertices,
            sites,
            log_reference: vector(field(value, "log_reference")?, n)?,
            interactions,
            gibbs,
        })
    }

    pub fn composition(&self, p: &Proportions) -> Composition {
        let mut oxides = [0.0; N];
        for (&fraction, formula) in p.iter().zip(&self.mass) {
            for (oxide, weight) in oxides.iter_mut().zip(formula) {
                *oxide += fraction * weight;
            }
        }
        oxides.map(|value| if value.abs() < 1e-12 { 0.0 } else { value })
    }

    pub fn feasible_step(&self, point: &Proportions, direction: &Proportions) -> f64 {
        self.constraint
            .iter()
            .filter_map(|normal| {
                let change = dot(direction, normal);
                (change < -1e-12).then(|| dot(point, normal).max(0.0) / -change)
            })
            .fold(1.0, f64::min)
    }
}

impl Calibration {
    fn read() -> Result<Self, String> {
        let value = json::parse(&crate::reference_data::METAPELITE.text()?)?;
        let axis = |key| -> Result<Vec<_>, String> {
            let values = array(field(&value, key)?)?
                .iter()
                .map(finite)
                .collect::<Result<Vec<_>, _>>()?;
            if values.len() < 2 || values.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err("Invalid thermodynamic domain.".into());
            }
            Ok(values)
        };
        let pressure_breaks = axis("pressure_breaks_kbar")?;
        let temperature_breaks = axis("temperature_breaks_c")?;
        let order = list(field(&value, "chebyshev_order")?, "polynomial order", 2, 2)?;
        let order = [finite(&order[0])? as usize, finite(&order[1])? as usize];
        if order.iter().any(|n| !(2..=16).contains(n)) {
            return Err("Invalid Gibbs polynomial order.".into());
        }
        let count = (pressure_breaks.len() - 1) * (temperature_breaks.len() - 1);
        let Value::Object(data) = field(&value, "phases")? else {
            return Err("Invalid metapelite phase library.".into());
        };
        let phases = data
            .iter()
            .map(|(code, phase)| Phase::read(code, phase, count, order[0] * order[1]))
            .collect::<Result<Vec<_>, _>>()?;
        let provenance = Value::object([
            ("data_format", label(&value, "format")?.into()),
            ("source", label(&value, "reference")?.into()),
            (
                "reference_release",
                field(&value, "reference_release")?.clone(),
            ),
            ("endmembers", field(&value, "endmembers")?.clone()),
            (
                "reference_revision",
                field(&value, "reference_revision")?.clone(),
            ),
            ("solution_models", field(&value, "solutions")?.clone()),
            (
                "max_checked_standard_state_error_kj_per_mol",
                number(&value, "standard_state_check_max_kj_mol")?.into(),
            ),
        ]);
        Ok(Self {
            pressure_breaks,
            temperature_breaks,
            order,
            phases,
            provenance,
        })
    }

    pub fn get() -> Result<&'static Self, String> {
        static CALIBRATION: OnceLock<Result<Calibration, String>> = OnceLock::new();
        CALIBRATION
            .get_or_init(Self::read)
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn state(
        &self,
        pressure_gpa: f64,
        temp_c: f64,
        math: crate::scalar_math::ScalarMath,
    ) -> Result<Vec<State<'_>>, String> {
        let p = pressure_gpa * 10.0;
        let (ip, xp) = locate(&self.pressure_breaks, p)
            .ok_or("Pressure is outside the metapelite calibration.")?;
        let (it, xt) = locate(&self.temperature_breaks, temp_c)
            .ok_or("Temperature is outside the metapelite calibration.")?;
        let [np, nt] = self.order;
        let bp = basis(xp);
        let dp = basis_derivative(xp, &bp);
        let pressure_scale = 20.0 / (self.pressure_breaks[ip + 1] - self.pressure_breaks[ip]);
        let bt = basis(xt);
        let panel = ip * (self.temperature_breaks.len() - 1) + it;
        let rt = R_KJ * (temp_c + 273.15);
        let evaluate = |row: &[f64], pressure_basis: &[f64]| {
            row.chunks_exact(nt)
                .zip(pressure_basis)
                .map(|(row, p)| p * row.iter().zip(&bt[..nt]).map(|(a, t)| a * t).sum::<f64>())
                .sum::<f64>()
        };
        Ok(self
            .phases
            .iter()
            .map(|phase| {
                let mut linear = [0.0; MAX_ENDMEMBERS];
                let mut pressure_derivative = [0.0; MAX_ENDMEMBERS];
                for (i, row) in phase.gibbs[panel].iter().enumerate() {
                    linear[i] = evaluate(row, &bp[..np]) + rt * phase.log_reference[i];
                    pressure_derivative[i] = evaluate(row, &dp[..np]) * pressure_scale;
                }
                let interactions = phase
                    .interactions
                    .iter()
                    .map(|&(i, j, [a, b, c])| (i, j, a + b * p + c * temp_c))
                    .collect();
                State {
                    phase,
                    math,
                    rt,
                    linear,
                    pressure_derivative,
                    interactions,
                }
            })
            .collect())
    }
}

fn locate(edges: &[f64], value: f64) -> Option<(usize, f64)> {
    let lo = *edges.first()?;
    let hi = *edges.last()?;
    if value < lo - 1e-10 || value > hi + 1e-10 || !value.is_finite() {
        return None;
    }
    let value = value.clamp(lo, hi);
    let i = (edges.partition_point(|x| *x <= value) - 1).min(edges.len() - 2);
    let x = 2.0 * (value - edges[i]) / (edges[i + 1] - edges[i]) - 1.0;
    Some((i, x))
}

fn basis(x: f64) -> [f64; 16] {
    let mut series = [1.0; 16];
    series[1] = x;
    for i in 2..series.len() {
        series[i] = 2.0 * x * series[i - 1] - series[i - 2];
    }
    series
}

fn basis_derivative(x: f64, basis: &[f64; 16]) -> [f64; 16] {
    let mut derivative = [0.0; 16];
    derivative[1] = 1.0;
    for i in 2..derivative.len() {
        derivative[i] = 2.0 * (basis[i - 1] + x * derivative[i - 1]) - derivative[i - 2];
    }
    derivative
}

pub(super) struct State<'a> {
    pub phase: &'a Phase,
    math: crate::scalar_math::ScalarMath,
    rt: f64,
    linear: Proportions,
    pressure_derivative: Proportions,
    interactions: Vec<(usize, usize, f64)>,
}

impl State<'_> {
    pub fn shifted(&self, dual: &Composition) -> Proportions {
        std::array::from_fn(|i| self.linear[i] - dot(&self.phase.mass[i], dual))
    }

    pub fn energy(
        &self,
        p: &Proportions,
        linear: &Proportions,
        gradient: Option<&mut Proportions>,
    ) -> f64 {
        let mut gradient = gradient;
        if let Some(g) = gradient.as_deref_mut() {
            *g = *linear;
        }
        let mut result = dot(p, linear);
        let volume = dot(p, &self.phase.volumes);
        let mut excess = 0.0;
        for &(i, j, w) in &self.interactions {
            let term = w / volume;
            excess += term * p[i] * p[j];
            if let Some(g) = gradient.as_deref_mut() {
                g[i] += term * p[j];
                g[j] += term * p[i];
            }
        }
        result += excess;
        if let Some(g) = gradient.as_deref_mut() {
            for (gi, vi) in g.iter_mut().zip(&self.phase.volumes) {
                *gi -= excess * vi / volume;
            }
        }
        for site in &self.phase.sites {
            let denominator = dot(p, &site.denominator);
            if denominator <= 1e-14 {
                continue;
            }
            let numerator = dot(p, &site.numerator).max(1e-14 * denominator);
            let log = self.math.ln(numerator / denominator);
            let amount = self.rt * dot(p, &site.exponents);
            result += amount * log;
            if let Some(g) = gradient.as_deref_mut() {
                for (i, gi) in g.iter_mut().enumerate() {
                    *gi += self.rt * site.exponents[i] * log
                        + amount
                            * (site.numerator[i] / numerator - site.denominator[i] / denominator);
                }
            }
        }
        result
    }

    pub fn gibbs(&self, p: &Proportions) -> f64 {
        self.energy(p, &self.linear, None)
    }

    pub fn molar_volume_cm3(&self, p: &Proportions) -> Option<f64> {
        // dG/dP at fixed temperature and composition. kJ/GPa equals cm³.
        let van_laar = dot(p, &self.phase.volumes);
        let excess_derivative: f64 = self
            .phase
            .interactions
            .iter()
            .map(|&(i, j, [_, per_kbar, _])| 10.0 * per_kbar / van_laar * p[i] * p[j])
            .sum();
        let volume = dot(p, &self.pressure_derivative) + excess_derivative;
        (volume.is_finite() && volume > 0.0).then_some(volume)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires local reference inputs"]
    fn solid_molar_volume_matches_the_pressure_response_of_gibbs_energy() {
        let calibration = Calibration::get().unwrap();
        let pressure = 0.75;
        let temperature = 620.0;
        let step = 0.0001;
        let math = crate::scalar_math::ScalarMath::Portable;
        let center = calibration.state(pressure, temperature, math).unwrap();
        let lower = calibration
            .state(pressure - step, temperature, math)
            .unwrap();
        let upper = calibration
            .state(pressure + step, temperature, math)
            .unwrap();
        for code in ["q", "bi", "g", "fsp"] {
            let index = center
                .iter()
                .position(|state| state.phase.code == code)
                .unwrap();
            let state = &center[index];
            let [first, last] = [
                state.phase.vertices.first().unwrap(),
                state.phase.vertices.last().unwrap(),
            ];
            let composition = std::array::from_fn(|i| 0.5 * (first[i] + last[i]));
            let estimate = (upper[index].gibbs(&composition) - lower[index].gibbs(&composition))
                / (2.0 * step);
            let volume = state.molar_volume_cm3(&composition).unwrap();
            assert!(
                (volume - estimate).abs() < 1e-4,
                "{code}: {volume:.6} vs {estimate:.6}"
            );
            if code == "q" {
                assert!(
                    (22.0..24.0).contains(&volume),
                    "quartz volume {volume} cm³/mol"
                );
            }
        }
    }
}
