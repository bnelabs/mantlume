//! Standard-state Gibbs energies and calibrated mineral activity–composition relations.

use crate::experiment::{field, fields, label, list, number};
use crate::json::{self, Value};
use std::sync::OnceLock;

pub(crate) const OXIDES: [&str; 11] = [
    "SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O",
];
pub(crate) const MOLAR_MASS: [f64; 11] = [
    60.0843, 101.9613, 56.0774, 40.3044, 71.844, 94.1960, 61.9789, 79.8658, 15.999, 70.9374,
    18.01528,
];
pub(crate) const OXYGEN: usize = 8;
pub(crate) const N: usize = OXIDES.len();
const MAX_ENDMEMBERS: usize = 12;
const R_KJ: f64 = 0.0083144;

pub(crate) type Composition<const M: usize = N> = [f64; M];
pub(crate) type Proportions = [f64; MAX_ENDMEMBERS];

pub(crate) fn phase_derivatives(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "Gibbs derivative model",
        &[
            "kind",
            "phase",
            "pressure_gpa",
            "temperature_c",
            "endmember_mole_fractions",
        ],
    )?;
    let calibration = Calibration::get()?;
    let pressure = number(input, "pressure_gpa")?;
    let temperature = number(input, "temperature_c")?;
    let phase = label(input, "phase")?;
    let states = calibration.enthalpy_states(
        pressure,
        temperature,
        crate::scalar_math::ScalarMath::Portable,
    )?;
    let state = states
        .iter()
        .find(|state| state.phase.code == phase)
        .ok_or("Choose a phase in the installed metapelite calibration.")?;
    let size = state.phase.endmembers.len();
    let proportions = vector(field(input, "endmember_mole_fractions")?, size)?;
    if (proportions.iter().sum::<f64>() - 1.0).abs() > 1e-12
        || proportions.iter().any(|&x| x < 0.0)
        || state
            .phase
            .constraint
            .iter()
            .any(|normal| dot(normal, &proportions) < -1e-12)
    {
        return Err("Supply feasible nonnegative endmember mole fractions summing to one.".into());
    }
    let mut gradient = [0.0; MAX_ENDMEMBERS];
    let gibbs = state.energy(&proportions, &state.linear, Some(&mut gradient));
    let enthalpy = state
        .molar_enthalpy_kj(&proportions)
        .ok_or("Missing phase enthalpy.")?;
    let composition = state
        .phase
        .endmembers
        .iter()
        .zip(&gradient)
        .take(size - 1)
        .map(|(code, derivative)| {
            Value::object([
                ("endmember", code.as_str().into()),
                (
                    "d_g_d_exchange_kj_mol",
                    (derivative - gradient[size - 1]).into(),
                ),
            ])
        })
        .collect();
    Ok(Value::object([
        ("phase", phase.into()),
        ("gibbs_kj_mol", gibbs.into()),
        (
            "d_g_d_p_kj_mol_gpa",
            state.pressure_slope(&proportions).into(),
        ),
        (
            "d_g_d_t_kj_mol_k",
            ((gibbs - enthalpy) / (temperature + 273.15)).into(),
        ),
        (
            "exchange_against",
            state.phase.endmembers[size - 1].as_str().into(),
        ),
        ("composition_derivatives", Value::Array(composition)),
        ("calibration_sha256", calibration.sha256.as_str().into()),
        ("calibration", calibration.provenance.clone()),
    ]))
}

pub(crate) fn dot<const N: usize>(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

struct Site {
    numerator: Proportions,
    denominator: Proportions,
    exponents: Proportions,
}

struct ScaledActivity {
    numerator: Proportions,
    denominator: Proportions,
    reference: Proportions,
    sites: Vec<Site>,
}

pub(crate) struct Phase<const M: usize = N> {
    pub code: String,
    pub required_oxide: Option<usize>,
    pub endmembers: Vec<String>,
    mass: [Composition<M>; MAX_ENDMEMBERS],
    volumes: Proportions,
    constraint: Vec<Proportions>,
    pub vertices: Vec<Proportions>,
    sites: Vec<Site>,
    log_reference: Proportions,
    scaled_activity: Option<ScaledActivity>,
    interactions: Vec<(usize, usize, [f64; 3])>,
    gibbs: Vec<Vec<Vec<f64>>>,
}

pub(crate) struct Calibration<const M: usize = N> {
    pub pressure_breaks: Vec<f64>,
    pub temperature_breaks: Vec<f64>,
    order: [usize; 2],
    pub phases: Vec<Phase<M>>,
    pub oxides: [&'static str; M],
    pub metapelite_branch_names: bool,
    pub provenance: Value,
    pub sha256: String,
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

impl<const M: usize> Phase<M> {
    fn read(
        code: &str,
        value: &Value,
        panels: usize,
        order: usize,
        molar_mass: &[f64; M],
    ) -> Result<Self, String> {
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
        let mut mass = [[0.0; M]; MAX_ENDMEMBERS];
        for (formula, dst) in formulas.iter().zip(&mut mass) {
            for (i, entry) in list(formula, "oxide coefficients", M, M)?
                .iter()
                .enumerate()
            {
                dst[i] = finite(entry)? * molar_mass[i] / 1000.0;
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
        let sites = |definition| {
            array(field(definition, "sites")?)?
                .iter()
                .map(|site| {
                    Ok(Site {
                        numerator: vector(field(site, "numerator")?, n)?,
                        denominator: vector(field(site, "denominator")?, n)?,
                        exponents: vector(field(site, "exponents")?, n)?,
                    })
                })
                .collect::<Result<_, String>>()
        };
        let scaled_activity = value
            .get("scaled_activity")
            .map(|group| {
                Ok::<_, String>(ScaledActivity {
                    numerator: vector(field(group, "numerator")?, n)?,
                    denominator: vector(field(group, "denominator")?, n)?,
                    reference: vector(field(group, "log_reference")?, n)?,
                    sites: sites(group)?,
                })
            })
            .transpose()?;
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
            required_oxide: None,
            endmembers,
            mass,
            volumes,
            constraint: vectors("constraints")?,
            vertices,
            sites: sites(value)?,
            log_reference: vector(field(value, "log_reference")?, n)?,
            scaled_activity,
            interactions,
            gibbs,
        })
    }

    pub fn composition(&self, p: &Proportions) -> Composition<M> {
        let mut oxides = [0.0; M];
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
        Self::parse(&crate::reference_data::METAPELITE.text()?)
    }

    fn parse(input: &str) -> Result<Self, String> {
        Self::parse_basis(
            &json::parse(input)?,
            crate::packs::sha256_hex(input.as_bytes()),
            OXIDES,
            &MOLAR_MASS,
            true,
        )
    }

    pub fn get() -> Result<&'static Self, String> {
        static CALIBRATION: OnceLock<Calibration> = OnceLock::new();
        if let Some(calibration) = CALIBRATION.get() {
            return Ok(calibration);
        }
        let calibration = Self::read()?;
        Ok(CALIBRATION.get_or_init(|| calibration))
    }
}

impl<const M: usize> Calibration<M> {
    pub(crate) fn parse_basis(
        value: &Value,
        sha256: String,
        oxides: [&'static str; M],
        molar_mass: &[f64; M],
        metapelite_branch_names: bool,
    ) -> Result<Self, String> {
        let axis = |key| -> Result<Vec<_>, String> {
            let values = array(field(value, key)?)?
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
        let order = list(field(value, "chebyshev_order")?, "polynomial order", 2, 2)?;
        let order = [finite(&order[0])? as usize, finite(&order[1])? as usize];
        if order.iter().any(|n| !(2..=16).contains(n)) {
            return Err("Invalid Gibbs polynomial order.".into());
        }
        let count = (pressure_breaks.len() - 1) * (temperature_breaks.len() - 1);
        let Value::Object(data) = field(value, "phases")? else {
            return Err("Invalid metapelite phase library.".into());
        };
        let phases = data
            .iter()
            .map(|(code, phase)| {
                let mut entry = Phase::read(code, phase, count, order[0] * order[1], molar_mass)?;
                entry.required_oxide = phase
                    .get("requires_oxide")
                    .map(|_| {
                        let name = label(phase, "requires_oxide")?;
                        oxides
                            .iter()
                            .position(|&oxide| oxide == name)
                            .ok_or_else(|| format!("Unknown required endmember oxide {name}."))
                    })
                    .transpose()?;
                Ok(entry)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut provenance = vec![
            ("data_format", label(value, "format")?.into()),
            ("source", label(value, "reference")?.into()),
            (
                "reference_release",
                field(value, "reference_release")?.clone(),
            ),
            ("endmembers", field(value, "endmembers")?.clone()),
            (
                "reference_revision",
                field(value, "reference_revision")?.clone(),
            ),
            ("solution_models", field(value, "solutions")?.clone()),
            (
                "max_checked_standard_state_error_kj_per_mol",
                number(value, "standard_state_check_max_kj_mol")?.into(),
            ),
        ];
        if let Some(correction) = value.get("activity_correction") {
            provenance.push(("activity_correction", correction.clone()));
        }
        Ok(Self {
            pressure_breaks,
            temperature_breaks,
            order,
            phases,
            oxides,
            metapelite_branch_names,
            provenance: Value::object(provenance),
            sha256,
        })
    }

    pub fn state(
        &self,
        pressure_gpa: f64,
        temp_c: f64,
        math: crate::scalar_math::ScalarMath,
    ) -> Result<Vec<State<'_, M>>, String> {
        self.states(pressure_gpa, temp_c, math, false)
    }

    pub fn enthalpy_states(
        &self,
        pressure_gpa: f64,
        temp_c: f64,
        math: crate::scalar_math::ScalarMath,
    ) -> Result<Vec<State<'_, M>>, String> {
        self.states(pressure_gpa, temp_c, math, true)
    }

    fn states(
        &self,
        pressure_gpa: f64,
        temp_c: f64,
        math: crate::scalar_math::ScalarMath,
        enthalpy: bool,
    ) -> Result<Vec<State<'_, M>>, String> {
        let p = pressure_gpa * 10.0;
        let (ip, xp) =
            locate(&self.pressure_breaks, p).ok_or("Pressure is outside the Gibbs calibration.")?;
        let (it, xt) = locate(&self.temperature_breaks, temp_c)
            .ok_or("Temperature is outside the Gibbs calibration.")?;
        let [np, nt] = self.order;
        let bp = basis(xp);
        let dp = basis_derivative(xp, &bp);
        let pressure_scale = 20.0 / (self.pressure_breaks[ip + 1] - self.pressure_breaks[ip]);
        let bt = basis(xt);
        let dt = enthalpy.then(|| basis_derivative(xt, &bt));
        let temperature_scale =
            2.0 / (self.temperature_breaks[it + 1] - self.temperature_breaks[it]);
        let panel = ip * (self.temperature_breaks.len() - 1) + it;
        let kelvin = temp_c + 273.15;
        let rt = R_KJ * kelvin;
        let evaluate = |row: &[f64], pressure_basis: &[f64], temperature_basis: &[f64]| {
            row.chunks_exact(nt)
                .zip(pressure_basis)
                .map(|(row, p)| {
                    p * row
                        .iter()
                        .zip(temperature_basis)
                        .map(|(a, t)| a * t)
                        .sum::<f64>()
                })
                .sum::<f64>()
        };
        Ok(self
            .phases
            .iter()
            .map(|phase| {
                let mut linear = [0.0; MAX_ENDMEMBERS];
                let mut pressure_derivative = [0.0; MAX_ENDMEMBERS];
                let mut enthalpy_kj = [0.0; MAX_ENDMEMBERS];
                for (i, row) in phase.gibbs[panel].iter().enumerate() {
                    let standard_state = evaluate(row, &bp[..np], &bt[..nt]);
                    linear[i] = standard_state + rt * phase.log_reference[i];
                    pressure_derivative[i] = evaluate(row, &dp[..np], &bt[..nt]) * pressure_scale;
                    if let Some(dt) = &dt {
                        let derivative = evaluate(row, &bp[..np], &dt[..nt]) * temperature_scale;
                        enthalpy_kj[i] = standard_state - kelvin * derivative;
                    }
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
                    enthalpy: enthalpy.then_some((p, enthalpy_kj)),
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

pub(crate) struct State<'a, const M: usize = N> {
    pub phase: &'a Phase<M>,
    math: crate::scalar_math::ScalarMath,
    rt: f64,
    linear: Proportions,
    pressure_derivative: Proportions,
    interactions: Vec<(usize, usize, f64)>,
    enthalpy: Option<(f64, Proportions)>,
}

impl<const M: usize> State<'_, M> {
    pub fn shifted(&self, dual: &Composition<M>) -> Proportions {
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
        result = self.add_site_energy(p, &self.phase.sites, result, gradient.as_deref_mut());
        if let Some(group) = &self.phase.scaled_activity {
            let denominator = dot(p, &group.denominator);
            if denominator > 1e-14 {
                let coordinate = (dot(p, &group.numerator) / denominator).max(0.0);
                let mut inner_gradient = group.reference.map(|x| self.rt * x);
                let entropy = self.add_site_energy(
                    p,
                    &group.sites,
                    self.rt * dot(p, &group.reference),
                    gradient.as_ref().map(|_| &mut inner_gradient),
                );
                result += coordinate * coordinate * entropy;
                if let Some(g) = gradient {
                    for i in 0..g.len() {
                        let slope =
                            (group.numerator[i] - coordinate * group.denominator[i]) / denominator;
                        g[i] +=
                            coordinate * (coordinate * inner_gradient[i] + 2.0 * entropy * slope);
                    }
                }
            }
        }
        result
    }

    fn add_site_energy(
        &self,
        p: &Proportions,
        sites: &[Site],
        mut result: f64,
        mut gradient: Option<&mut Proportions>,
    ) -> f64 {
        for site in sites {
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
        let volume = self.pressure_slope(p);
        (volume.is_finite() && volume > 0.0).then_some(volume)
    }

    fn pressure_slope(&self, p: &Proportions) -> f64 {
        // dG/dP at fixed temperature and composition. kJ/GPa equals cm³.
        let van_laar = dot(p, &self.phase.volumes);
        let excess_derivative: f64 = self
            .phase
            .interactions
            .iter()
            .map(|&(i, j, [_, per_kbar, _])| 10.0 * per_kbar / van_laar * p[i] * p[j])
            .sum();
        dot(p, &self.pressure_derivative) + excess_derivative
    }

    pub fn molar_enthalpy_kj(&self, p: &Proportions) -> Option<f64> {
        let (pressure_kbar, standard_state) = self.enthalpy.as_ref()?;
        let van_laar = dot(p, &self.phase.volumes);
        // Terms proportional to absolute temperature, including site activities,
        // cancel in G − T dG/dT. The excess coefficients are fitted in Celsius.
        let excess: f64 = self
            .phase
            .interactions
            .iter()
            .map(|&(i, j, [a, b, c])| (a + b * pressure_kbar - 273.15 * c) / van_laar * p[i] * p[j])
            .sum();
        let enthalpy = dot(p, standard_state) + excess;
        enthalpy.is_finite().then_some(enthalpy)
    }
}

#[cfg(test)]
pub(crate) fn synthetic_calibration() -> Calibration {
    Calibration::parse(include_str!(
        "../../tests/fixtures/synthetic-metapelite-thermodynamics.json"
    ))
    .expect("valid synthetic calibration")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scalar_math::ScalarMath;

    fn finite_difference_enthalpy(
        calibration: &Calibration,
        phase: usize,
        pressure: f64,
        temperature: f64,
        composition: &Proportions,
    ) -> f64 {
        let inverse = 1.0 / (temperature + 273.15);
        let step = 1e-8;
        let gibbs_over_temperature = |inverse: f64| {
            let states = calibration
                .state(pressure, 1.0 / inverse - 273.15, ScalarMath::Portable)
                .unwrap();
            inverse * states[phase].gibbs(composition)
        };
        (gibbs_over_temperature(inverse + step) - gibbs_over_temperature(inverse - step))
            / (2.0 * step)
    }

    #[test]
    fn synthetic_enthalpy_includes_temperature_dependent_excess_energy() {
        let calibration = synthetic_calibration();
        let states = calibration
            .enthalpy_states(0.8, 620.0, ScalarMath::Portable)
            .unwrap();
        let phase = states
            .iter()
            .position(|state| state.phase.code == "mx")
            .unwrap();
        let mut composition = Proportions::default();
        composition[..2].copy_from_slice(&[0.25, 0.75]);
        let analytical = states[phase].molar_enthalpy_kj(&composition).unwrap();
        let independent = finite_difference_enthalpy(&calibration, phase, 0.8, 620.0, &composition);
        assert!(
            (analytical - (-1.274_903_125)).abs() < 1e-12,
            "{analytical}"
        );
        assert!(
            (analytical - independent).abs() < 1e-8,
            "{analytical} vs {independent}"
        );
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn calibrated_enthalpies_match_finite_differences() {
        let calibration = Calibration::get().unwrap();
        let (pressure, temperature) = (0.75, 622.0);
        let states = calibration
            .enthalpy_states(pressure, temperature, ScalarMath::Portable)
            .unwrap();
        for (phase, state) in states.iter().enumerate() {
            let [first, last] = [
                state.phase.vertices.first().unwrap(),
                state.phase.vertices.last().unwrap(),
            ];
            let composition = std::array::from_fn(|i| (first[i] + last[i]) / 2.0);
            let analytical = state.molar_enthalpy_kj(&composition).unwrap();
            let independent =
                finite_difference_enthalpy(calibration, phase, pressure, temperature, &composition);
            assert!(
                (analytical - independent).abs() < 3e-5,
                "{}: {analytical} vs {independent}",
                state.phase.code
            );
        }
    }

    #[test]
    fn synthetic_volume_matches_the_analytical_and_centered_pressure_derivatives() {
        let calibration = synthetic_calibration();
        let (pressure, temperature, step) = (0.8, 620.0, 0.0001);
        let states = |pressure| {
            calibration
                .state(pressure, temperature, ScalarMath::Portable)
                .unwrap()
        };
        let center = states(pressure);
        let index = center
            .iter()
            .position(|state| state.phase.code == "mx")
            .unwrap();
        let mut composition = Proportions::default();
        composition[..2].copy_from_slice(&[0.25, 0.75]);
        let derivative = (states(pressure + step)[index].gibbs(&composition)
            - states(pressure - step)[index].gibbs(&composition))
            / (2.0 * step);
        // The normalized pressure is 0.5. The endmember derivatives are 20 and
        // 22.5 kJ/GPa/mol. The pressure term of the interaction adds 0.375.
        let volume = center[index].molar_volume_cm3(&composition).unwrap();
        assert!((volume - 22.25).abs() < 1e-12);
        assert!((volume - derivative).abs() < 1e-8);
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn solid_molar_volume_matches_the_pressure_response_of_gibbs_energy() {
        let calibration = Calibration::get().unwrap();
        let pressure = 0.75;
        let temperature = 620.0;
        let step = 0.0001;
        let math = ScalarMath::Portable;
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
