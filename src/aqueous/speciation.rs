//! Mass-action chemistry at fixed temperature and pressure, using log activities.

use crate::{
    experiment::{field, fields, label},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
    science::{analytical_log_k, davies_at},
};
use std::f64::consts::LN_10;

pub(crate) const FORMAT: &str = "aqueous-speciation-charge-balanced/v1";
pub(crate) const EH_PH: &str = "aqueous-eh-ph-predominance/v1";
const DB: &str = "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat";
const M: usize = 11;
const H: usize = M;
const E: usize = M + 1;
const CA: usize = 0;
const MG: usize = 1;
const NA: usize = 2;
const K: usize = 3;
const BA: usize = 4;
const SR: usize = 5;
const FE: usize = 6;
const CL: usize = 7;
const S: usize = 8;
const C: usize = 9;
const SI: usize = 10;
const NAMES: [&str; M] = [
    "Ca", "Mg", "Na", "K", "Ba", "Sr", "Fe", "Cl", "S", "C", "Si",
];
const MASTER: [(&str, i32, f64, f64); M] = [
    ("Ca+2", 2, 5.0, 0.165),
    ("Mg+2", 2, 5.5, 0.2),
    ("Na+", 1, 4.08, 0.082),
    ("K+", 1, 3.5, 0.015),
    ("Ba+2", 2, 4.0, 0.153),
    ("Sr+2", 2, 5.26, 0.121),
    ("Fe+2", 2, 6.0, 0.0),
    ("Cl-", -1, 3.63, 0.017),
    ("SO4-2", -2, 5.0, -0.04),
    ("CO3-2", -2, 5.4, 0.0),
    ("H4SiO4", 0, 0.0, 0.0),
];

#[derive(Clone, Copy)]
enum Constant {
    Vanthoff(f64, f64),
    Analytical([f64; 6]),
}
use Constant::{Analytical as A, Vanthoff as V};

impl Constant {
    fn at(self, t: f64) -> f64 {
        match self {
            A(coefficients) => analytical_log_k(t, coefficients),
            V(value, kcal) => {
                value - kcal * 4184.0 / (8.31446261815324 * LN_10) * (1.0 / t - 1.0 / 298.15)
            }
        }
    }
}

struct Species {
    name: &'static str,
    charge: i32,
    gamma: [f64; 2],
    stoichiometry: &'static [(usize, i32)],
    constant: Constant,
    alkalinity: f64,
}

const CO2: Constant = A([464.1965, 0.09344813, -26986.16, -165.75951, 2248628.9, 0.0]);
const HENRY: Constant = A([10.5624, -0.023547, -3972.8, 0.0, 587460.0, 1.9194e-5]);
const FE3: Constant = V(-13.02, 9.68);
const HS: Constant = V(33.65, -60.14);
const SODIUM_BICARBONATE_ENTHALPY_K: f64 = 21_000.0 / (8.31446261815324 * LN_10);

macro_rules! species {
    ($name:literal, $z:expr, $a:expr, $b:expr, [$($term:expr),+], $k:expr, $alk:expr) => {
        Species { name: $name, charge: $z, gamma: [$a, $b], stoichiometry: &[$($term),+], constant: $k, alkalinity: $alk }
    };
}

const SPECIES: &[Species] = &[
    species!(
        "OH-",
        -1,
        3.5,
        0.0,
        [(H, -1)],
        A([
            293.29227,
            0.1360833,
            -10576.913,
            -123.73158,
            0.0,
            -6.996455e-5
        ]),
        1.0
    ),
    species!(
        "HCO3-",
        -1,
        5.4,
        0.0,
        [(C, 1), (H, 1)],
        A([107.8871, 0.03252849, -5151.79, -38.92561, 563713.9, 0.0]),
        1.0
    ),
    species!("CO2", 0, 0.0, 0.066, [(C, 1), (H, 2)], CO2, 0.0),
    species!(
        "HSO4-",
        -1,
        4.0,
        0.0,
        [(S, 1), (H, 1)],
        A([-56.889, 0.006473, 2307.9, 19.8858, 0.0, 0.0]),
        -1.0
    ),
    species!(
        "CaCO3",
        0,
        0.0,
        0.0,
        [(CA, 1), (C, 1)],
        A([-1228.732, -0.29944, 35512.75, 485.818, 0.0, 0.0]),
        2.0
    ),
    species!(
        "CaHCO3+",
        1,
        6.0,
        0.0,
        [(CA, 1), (C, 1), (H, 1)],
        A([-6.009, 0.03377, 2044.0, 0.0, 0.0, 0.0]),
        1.0
    ),
    species!("CaSO4", 0, 0.0, 0.0, [(CA, 1), (S, 1)], V(2.25, 1.325), 0.0),
    species!(
        "CaOH+",
        1,
        5.0,
        0.0,
        [(CA, 1), (H, -1)],
        V(-12.78, 0.0),
        1.0
    ),
    species!(
        "MgCO3",
        0,
        0.0,
        0.0,
        [(MG, 1), (C, 1)],
        A([0.991, 0.00667, 0.0, 0.0, 0.0, 0.0]),
        2.0
    ),
    species!(
        "MgHCO3+",
        1,
        4.0,
        0.0,
        [(MG, 1), (C, 1), (H, 1)],
        A([48.6721, 0.03252849, -2614.335, -18.00263, 563713.9, 0.0]),
        1.0
    ),
    species!(
        "MgSO4",
        0,
        0.0,
        0.2,
        [(MG, 1), (S, 1)],
        A([0.0, 0.00964, -136.0, 0.0, 0.0, 0.0]),
        0.0
    ),
    species!(
        "Mg(SO4)2-2",
        -2,
        7.0,
        0.047,
        [(MG, 1), (S, 2)],
        A([0.0, 0.00813, -136.0, 0.0, 86040.0, 0.0]),
        0.0
    ),
    species!(
        "MgOH+",
        1,
        6.5,
        0.0,
        [(MG, 1), (H, -1)],
        V(-11.44, 15.952),
        1.0
    ),
    species!(
        "NaHCO3",
        0,
        0.0,
        0.2,
        [(NA, 1), (C, 1), (H, 1)],
        // Combine Na⁺ + HCO₃⁻ with the analytical bicarbonate formation constant.
        A([
            107.8871 - 0.06 + SODIUM_BICARBONATE_ENTHALPY_K / 298.15,
            0.03252849,
            -5151.79 - SODIUM_BICARBONATE_ENTHALPY_K,
            -38.92561,
            563713.9,
            0.0
        ]),
        1.0
    ),
    species!(
        "NaSO4-",
        -1,
        5.5,
        0.0,
        [(NA, 1), (S, 1)],
        A([255.903, 0.10057, 0.0, -111.138, -859830.0, 0.0]),
        0.0
    ),
    species!(
        "KSO4-",
        -1,
        5.4,
        0.19,
        [(K, 1), (S, 1)],
        A([-3.0246, 0.009986, 0.0, 0.0, 109300.0, 0.0]),
        0.0
    ),
    species!("BaSO4", 0, 0.0, 0.0, [(BA, 1), (S, 1)], V(2.7, 0.0), 0.0),
    species!("SrSO4", 0, 0.0, 0.0, [(SR, 1), (S, 1)], V(2.29, 2.08), 0.0),
    species!(
        "H3SiO4-",
        -1,
        4.0,
        0.0,
        [(SI, 1), (H, -1)],
        A([-302.3724, -0.050698, 15669.69, 108.18466, -1119669.0, 0.0]),
        1.0
    ),
    species!("FeOH+", 1, 5.0, 0.0, [(FE, 1), (H, -1)], V(-9.5, 13.2), 1.0),
    species!("FeCO3", 0, 0.0, 0.0, [(FE, 1), (C, 1)], V(4.38, 0.0), 2.0),
    species!("FeSO4", 0, 0.0, 0.0, [(FE, 1), (S, 1)], V(2.25, 3.23), 0.0),
];

const REDOX: &[Species] = &[
    species!(
        "Fe+3",
        3,
        9.0,
        0.0,
        [(FE, 1), (E, -1)],
        V(-13.02, 9.68),
        0.0
    ),
    species!(
        "FeOH+2",
        2,
        5.0,
        0.0,
        [(FE, 1), (E, -1), (H, -1)],
        V(-15.21, 20.08),
        1.0
    ),
    species!(
        "Fe(OH)2+",
        1,
        5.4,
        0.0,
        [(FE, 1), (E, -1), (H, -2)],
        V(-18.69, 26.78),
        2.0
    ),
    species!(
        "Fe(OH)3",
        0,
        0.0,
        0.0,
        [(FE, 1), (E, -1), (H, -3)],
        V(-25.58, 34.48),
        3.0
    ),
    species!(
        "Fe(OH)4-",
        -1,
        5.4,
        0.0,
        [(FE, 1), (E, -1), (H, -4)],
        V(-34.62, 41.58),
        4.0
    ),
    species!("HS-", -1, 3.5, 0.0, [(S, 1), (H, 9), (E, 8)], HS, 1.0),
    species!(
        "H2S",
        0,
        0.0,
        0.0,
        [(S, 1), (H, 10), (E, 8)],
        V(40.644, -65.44),
        0.0
    ),
];

struct Water {
    targets: [f64; M],
    temperature_k: f64,
    davies: bool,
    a: f64,
    open_co2_atm: Option<f64>,
    alkalinity: Option<f64>,
    balance_on: Option<usize>,
    pe: Option<f64>,
    forced_ph: Option<f64>,
}

fn power10(log: f64) -> f64 {
    exp(LN_10 * log.clamp(-300.0, 150.0))
}
fn log10(n: f64) -> f64 {
    ln(n) / LN_10
}

struct Solution {
    values: Vec<(&'static str, f64, f64)>,
    log_a: [f64; M + 2],
    totals: [f64; M],
    ionic: f64,
    charge: f64,
    alkalinity: f64,
    ferrous: f64,
    ferric: f64,
}

impl Water {
    fn read(request: &Value) -> Result<Self, String> {
        fields(
            request,
            "aqueous solution",
            &[
                "source",
                "totals_mol_kgw",
                "temperature_c",
                "activity_model",
                "boundary",
                "eh_v",
                "balance_on",
            ],
        )?;
        label(request, "source")?;
        let totals = field(request, "totals_mol_kgw")?;
        fields(totals, "aqueous component", &NAMES)?;
        let mut targets = [0.0; M];
        for (i, key) in NAMES.iter().enumerate() {
            if totals.get(key).is_some() {
                targets[i] = bounded(totals, key, 0.0, 1.0)?;
            }
        }
        let boundary = field(request, "boundary")?;
        fields(
            boundary,
            "carbon boundary",
            &["kind", "pco2_atm", "alkalinity_eq_kgw"],
        )?;
        let (open_co2_atm, alkalinity) = match label(boundary, "kind")? {
            "closed-dic" => (None, None),
            "closed-alkalinity" => (
                None,
                Some(bounded(boundary, "alkalinity_eq_kgw", -0.1, 0.5)?),
            ),
            "fixed-pco2" => (Some(bounded(boundary, "pco2_atm", 1e-10, 100.0)?), None),
            _ => return Err("Use closed-dic, closed-alkalinity or fixed-pco2.".into()),
        };
        if open_co2_atm.is_some() && targets[C] > 0.0 {
            return Err("A fixed gas boundary supplies dissolved inorganic carbon.".into());
        }
        let balance_on = match request
            .get("balance_on")
            .map(|_| label(request, "balance_on"))
            .transpose()?
        {
            None => None,
            Some("Na") => Some(NA),
            Some("Cl") => Some(CL),
            _ => return Err("Choose Na or Cl as the adjustable strong ion.".into()),
        };
        let temperature = bounded(request, "temperature_c", 5.0, 60.0)?;
        let temperature_k = temperature + 273.15;
        let pe_per_v = 96_485.332_12 / (8.314_462_618_153_24 * temperature_k * LN_10);
        Ok(Self {
            targets,
            temperature_k,
            open_co2_atm,
            alkalinity,
            balance_on,
            forced_ph: None,
            a: davies_at(temperature).map_err(|e| e.to_string())?,
            davies: match label(request, "activity_model")? {
                "davies" => true,
                "wateq-b-dot" => false,
                _ => return Err("Choose davies or wateq-b-dot.".into()),
            },
            pe: request
                .get("eh_v")
                .map(|_| bounded(request, "eh_v", -1.0, 1.2))
                .transpose()?
                .map(|eh| eh * pe_per_v),
        })
    }

    fn active(&self, i: usize) -> bool {
        i >= M
            || self.targets[i] > 0.0
            || self.balance_on == Some(i)
            || (i == C && self.open_co2_atm.is_some())
    }

    fn state(&self, variables: &[usize], x: &[f64], report: bool) -> Solution {
        let mut log_a = [f64::NEG_INFINITY; M + 2];
        for (&i, &a) in variables.iter().zip(x) {
            log_a[i] = a;
        }
        if let Some(ph) = self.forced_ph {
            log_a[H] = -ph;
        }
        if let Some(pe) = self.pe {
            log_a[E] = -pe;
        }
        if let Some(pc) = self.open_co2_atm {
            log_a[C] = log10(pc) + HENRY.at(self.temperature_k)
                - CO2.at(self.temperature_k)
                - 2.0 * log_a[H];
        }
        let i_guess = power10(x[x.len() - 1]);
        let root = i_guess.sqrt();
        let mut values = Vec::new();
        let mut totals = [0.0; M];
        let (mut ionic, mut charge, mut alkalinity, mut ferrous, mut ferric) =
            (0.0, 0.0, 0.0, 0.0, 0.0);
        let mut add = |name,
                       a: f64,
                       (z, size, b): (i32, f64, f64),
                       terms: &[(usize, i32)],
                       alk,
                       is_ferric| {
            let z = f64::from(z);
            let g = if self.davies {
                -self.a * z * z * (root / (1.0 + root) - 0.3 * i_guess)
            } else {
                -self.a * z * z * root / (1.0 + 0.3289 * size * root) + b * i_guess
            };
            let m = power10(a - g);
            for &(i, atoms) in terms {
                if i < M {
                    totals[i] += m * f64::from(atoms);
                }
                if i == FE {
                    if is_ferric {
                        ferric += m;
                    } else {
                        ferrous += m;
                    }
                }
            }
            ionic += 0.5 * z * z * m;
            charge += z * m;
            alkalinity += alk * m;
            if report {
                values.push((name, m, a));
            }
        };
        for (i, &(name, z, size, b)) in MASTER.iter().enumerate() {
            if self.active(i) {
                add(
                    name,
                    log_a[i],
                    (z, size, b),
                    &[(i, 1)],
                    if i == C { 2.0 } else { 0.0 },
                    false,
                );
            }
        }
        add("H+", log_a[H], (1, 9.0, 0.0), &[], -1.0, false);
        let redox = if self.pe.is_some() { REDOX } else { &[] };
        for species in SPECIES.iter().chain(redox) {
            if species.stoichiometry.iter().all(|&(i, _)| self.active(i)) {
                let a = species.constant.at(self.temperature_k)
                    + species
                        .stoichiometry
                        .iter()
                        .map(|&(i, n)| f64::from(n) * log_a[i])
                        .sum::<f64>();
                add(
                    species.name,
                    a,
                    (species.charge, species.gamma[0], species.gamma[1]),
                    species.stoichiometry,
                    species.alkalinity,
                    species.stoichiometry.contains(&(E, -1)),
                );
            }
        }
        Solution {
            values,
            totals,
            log_a,
            ionic,
            charge,
            alkalinity,
            ferrous,
            ferric,
        }
    }

    fn solve(&self) -> Result<Solution, String> {
        let use_balance = self.alkalinity.is_some() || self.forced_ph.is_some();
        if use_balance != self.balance_on.is_some() {
            return Err(
                "Select an adjustable strong ion only for a specified alkalinity or pH.".into(),
            );
        }
        if self.alkalinity.is_some() && self.forced_ph.is_some() {
            return Err("An Eh–pH grid requires a closed-DIC or fixed-pCO₂ boundary.".into());
        }
        let mut variables: Vec<_> = (0..M)
            .filter(|&i| self.active(i) && (i != C || self.open_co2_atm.is_none()))
            .collect();
        if self.forced_ph.is_none() {
            variables.push(H);
        }
        let strength = self.targets.iter().sum::<f64>().max(0.001);
        let mut x: Vec<_> = variables
            .iter()
            .map(|&i| {
                if i == H {
                    -7.0
                } else if i == C {
                    log10(self.targets[i].max(1e-12)) - 3.0
                } else {
                    log10(self.targets[i].max(1e-7))
                }
            })
            .collect();
        x.push(log10((strength * 0.5).max(1e-7)));
        let residual = |x: &[f64]| {
            let state = self.state(&variables, x, false);
            let mut r: Vec<_> = variables
                .iter()
                .filter(|&&i| i < M && Some(i) != self.balance_on)
                .map(|&i| log10(state.totals[i].max(1e-300) / self.targets[i]))
                .collect();
            r.push(state.charge / strength);
            if let Some(target) = self.alkalinity {
                r.push((state.alkalinity - target) / strength);
            }
            r.push(log10(state.ionic.max(1e-300)) - x[x.len() - 1]);
            r
        };
        let norm = |v: &[f64]| v.iter().map(|r| r.abs()).fold(0.0, f64::max);
        for _ in 0..90 {
            let r = residual(&x);
            let max = norm(&r);
            if max <= 2e-13 {
                let state = self.state(&variables, &x, true);
                let bound = if self.davies { 0.1 } else { 1.0 };
                if state.ionic > bound + 1e-12 {
                    return Err(format!(
                        "The solved ionic strength exceeds {bound} mol/kg water for the chosen activity model."
                    ));
                }
                if state.charge.abs() > 1e-12 {
                    return Err("The solution fails the electroneutrality tolerance.".into());
                }
                return Ok(state);
            }
            let len = x.len();
            let mut jacobian = vec![vec![0.0; len]; len];
            for j in 0..len {
                let step = 1e-5;
                let mut plus = x.clone();
                plus[j] += step;
                let mut minus = x.clone();
                minus[j] -= step;
                for (i, (above, below)) in residual(&plus)
                    .into_iter()
                    .zip(residual(&minus))
                    .enumerate()
                {
                    jacobian[i][j] = (above - below) / (2.0 * step);
                }
            }
            let delta = linear(jacobian, r.into_iter().map(|v| -v).collect())?;
            let mut rate = (4.0 / norm(&delta)).min(1.0);
            let mut next = None;
            for _ in 0..26 {
                let trial: Vec<_> = x.iter().zip(&delta).map(|(s, d)| s + rate * d).collect();
                if norm(&residual(&trial)) < max && trial.iter().all(|v| (-280.0..=4.0).contains(v))
                {
                    next = Some(trial);
                    break;
                }
                rate *= 0.5;
            }
            x = next.ok_or("The charge-balance Newton step cannot reduce the residual. Review the boundary and ion totals.")?;
        }
        Err("Charge-balanced speciation exceeded the Newton iteration budget.".into())
    }
}

fn linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>, String> {
    for j in 0..b.len() {
        let pivot = (j..b.len())
            .max_by(|&i, &k| a[i][j].abs().total_cmp(&a[k][j].abs()))
            .ok_or("Missing Jacobian pivot.")?;
        a.swap(j, pivot);
        b.swap(j, pivot);
        if a[j][j].abs() < 1e-17 || !a[j][j].is_finite() {
            return Err("The speciation Jacobian is singular for these constraints.".into());
        }
        let (before, after) = a.split_at_mut(j + 1);
        let pivot_row = &before[j];
        for (i, row) in after.iter_mut().enumerate() {
            let factor = row[j] / pivot_row[j];
            for (entry, pivot) in row[j + 1..].iter_mut().zip(&pivot_row[j + 1..]) {
                *entry -= factor * pivot;
            }
            let i = i + j + 1;
            b[i] -= factor * b[j];
        }
    }
    for i in (0..b.len()).rev() {
        b[i] = (b[i]
            - a[i][i + 1..]
                .iter()
                .zip(&b[i + 1..])
                .map(|(a, b)| a * b)
                .sum::<f64>())
            / a[i][i];
    }
    Ok(b)
}

fn saturation(s: &Solution, t: f64) -> Value {
    let a = s.log_a;
    let value = |log_iap: f64, k: Constant| {
        if log_iap.is_finite() {
            (log_iap - k.at(t)).into()
        } else {
            Value::Null
        }
    };
    let log_fe3 = a[FE] - a[E] + FE3.at(t);
    let log_hs = a[S] + 9.0 * a[H] + 8.0 * a[E] + HS.at(t);
    Value::object([
        (
            "calcite",
            value(a[CA] + a[C], A([17.118, -0.046528, -3496.0, 0.0, 0.0, 0.0])),
        ),
        (
            "aragonite",
            value(
                a[CA] + a[C],
                A([-171.9773, -0.077993, 2903.293, 71.595, 0.0, 0.0]),
            ),
        ),
        (
            "dolomite",
            value(
                a[CA] + a[MG] + 2.0 * a[C],
                A([31.283, -0.0898, -6438.0, 0.0, 0.0, 0.0]),
            ),
        ),
        ("magnesite", value(a[MG] + a[C], V(-7.834, -6.169))),
        (
            "gypsum",
            value(a[CA] + a[S], A([93.7, 0.00599, -4000.0, -35.019, 0.0, 0.0])),
        ),
        (
            "anhydrite",
            value(a[CA] + a[S], A([84.9, 0.0, -3135.12, -31.79, 0.0, 0.0])),
        ),
        (
            "barite",
            value(
                a[BA] + a[S],
                A([-282.43, -0.08972, 5822.0, 113.08, 0.0, 0.0]),
            ),
        ),
        (
            "celestite",
            value(a[SR] + a[S], A([-7.14, 0.00611, 75.0, 0.0, 0.0, -1.79e-5])),
        ),
        (
            "amorphous_silica",
            value(a[SI], A([-0.26, 0.0, -731.0, 0.0, 0.0, 0.0])),
        ),
        (
            "quartz",
            value(a[SI], A([0.41, 0.0, -1309.0, 0.0, 0.0, 0.0])),
        ),
        ("halite", value(a[NA] + a[CL], V(1.57, 1.37))),
        (
            "amorphous_ferric_hydroxide",
            if a[E].is_finite() {
                value(log_fe3 - 3.0 * a[H], V(4.891, 0.0))
            } else {
                Value::Null
            },
        ),
        ("siderite", value(a[FE] + a[C], V(-10.89, -2.48))),
        (
            "pyrite",
            if a[E].is_finite() {
                value(
                    a[FE] + 2.0 * log_hs - 2.0 * a[H] - 2.0 * a[E],
                    V(-18.479, 11.3),
                )
            } else {
                Value::Null
            },
        ),
    ])
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    if request.get("activity_model").and_then(Value::text) == Some("pitzer") {
        return super::brine::run(request);
    }
    let scenario = Water::read(request)?;
    let result = scenario.solve()?;
    let species = result
        .values
        .iter()
        .map(|&(n, m, a)| {
            Value::object([
                ("species", n.into()),
                ("mol_kgw", m.into()),
                ("log10_activity", a.into()),
            ])
        })
        .collect();
    Ok(receipt(FORMAT, request, Value::object([
        ("ph", (-result.log_a[H]).into()),
        ("pe", scenario.pe.map_or(Value::Null, Value::from)),
        ("ionic_strength_mol_kgw", result.ionic.into()),
        ("electroneutrality_residual_eq_kgw", result.charge.into()),
        ("alkalinity_eq_kgw", result.alkalinity.into()),
        ("species", Value::Array(species)),
        ("component_totals_mol_kgw", Value::object(NAMES.into_iter().zip(result.totals.map(Value::from)))),
        ("saturation_indices", saturation(&result, scenario.temperature_k)),
        ("reference", DB.into()),
        ("magnesite_reference", "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/pitzer.dat".into()),
        ("scope", "Selected aqueous species at unit water activity. Saturation indices measure driving force without equilibrating solids. Redox reactions use the prescribed Eh.".into()),
    ])))
}

pub(crate) fn diagram(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Eh–pH grid",
        &[
            "solution", "ph_min", "ph_max", "eh_min_v", "eh_max_v", "ph_cells", "eh_cells",
        ],
    )?;
    let mut model = Water::read(field(request, "solution")?)?;
    let ph = bounded(request, "ph_min", 0.0, 14.0)?;
    let dp = bounded(request, "ph_max", ph, 14.0)? - ph;
    let eh = bounded(request, "eh_min_v", -1.0, 1.2)?;
    let de = bounded(request, "eh_max_v", eh, 1.2)? - eh;
    let (nx, ny) = (
        count(request, "ph_cells", 2, 48)?,
        count(request, "eh_cells", 2, 48)?,
    );
    if dp == 0.0 || de == 0.0 {
        return Err("Choose distinct pH and Eh grid bounds.".into());
    }
    if model.balance_on.is_none() || model.alkalinity.is_some() {
        return Err("Select Na or Cl to enforce charge balance for the imposed pH values.".into());
    }
    let mut cells = Vec::new();
    for i in 0..nx {
        let x = ph + dp * i as f64 / (nx - 1) as f64;
        model.forced_ph = Some(x);
        for j in 0..ny {
            let y = eh + de * j as f64 / (ny - 1) as f64;
            model.pe =
                Some(y * 96_485.332_12 / (8.314_462_618_153_24 * model.temperature_k * LN_10));
            let value = match model.solve() {
                Ok(s) => Value::object([
                    (
                        "predominant_dissolved_iron_valence",
                        if s.ferrous + s.ferric == 0.0 {
                            Value::Null
                        } else if s.ferric > s.ferrous {
                            "Fe(III)".into()
                        } else {
                            "Fe(II)".into()
                        },
                    ),
                    ("saturation_indices", saturation(&s, model.temperature_k)),
                    ("electroneutrality_residual_eq_kgw", s.charge.into()),
                ]),
                Err(message) => Value::object([("unsupported", message.into())]),
            };
            cells.push(Value::object([
                ("ph", x.into()),
                ("eh_v", y.into()),
                ("result", value),
            ]));
        }
    }
    Ok(receipt(
        EH_PH,
        request,
        Value::object([("grid", Value::Array(cells)), ("reference", DB.into())]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::{list, number};

    #[test]
    fn agrees_with_independent_phreeqc_controls() {
        let fixture = crate::json::parse(include_str!(
            "../../tests/fixtures/aqueous-phreeqc-v3.8.6.json"
        ))
        .unwrap();
        let maximum_charge = number(&fixture, "electroneutrality_tolerance_eq_kgw").unwrap();
        for case in list(field(&fixture, "cases").unwrap(), "PHREEQC controls", 5, 5).unwrap() {
            let name = label(case, "case").unwrap();
            let report = run(field(case, "request").unwrap()).unwrap();
            let result = field(&report, "result").unwrap();
            let expected = field(case, "expected").unwrap();
            let tolerances = field(case, "absolute_tolerance").unwrap();
            let check = |observed: &Value, reference: &Value, key, limit: f64| {
                let delta = number(observed, key).unwrap() - number(reference, key).unwrap();
                assert!(
                    delta.abs() <= limit,
                    "{name}, {key}: difference {delta}, tolerance {limit}"
                );
            };
            for key in ["ph", "ionic_strength_mol_kgw", "water_activity"] {
                if expected.get(key).is_some() {
                    check(result, expected, key, number(tolerances, key).unwrap());
                }
            }
            let phase_indices = field(expected, "saturation_indices").unwrap();
            let Value::Object(indices) = phase_indices else {
                panic!("{name}: expected phase indices");
            };
            for phase in indices.keys() {
                check(
                    field(result, "saturation_indices").unwrap(),
                    phase_indices,
                    phase,
                    number(tolerances, "saturation_indices").unwrap(),
                );
            }
            if let Some(Value::Object(activities)) = expected.get("log10_activities") {
                let limit = number(tolerances, "log10_activities").unwrap();
                let species = list(field(result, "species").unwrap(), "species", 1, 256).unwrap();
                for (name, reference) in activities {
                    let row = species
                        .iter()
                        .find(|row| row.get("species").and_then(Value::text) == Some(name))
                        .unwrap();
                    let delta =
                        number(row, "log10_activity").unwrap() - reference.number().unwrap();
                    assert!(
                        delta.abs() <= limit,
                        "{name}: log activity difference {delta}"
                    );
                }
            }
            let remaining = number(result, "electroneutrality_residual_eq_kgw").unwrap();
            assert!(
                remaining.abs() < maximum_charge,
                "{name}: charge {remaining}"
            );
        }
    }

    #[test]
    fn closed_pure_water_and_carbonate_solution_are_charge_balanced() {
        let input = |totals| {
            Value::object([
                ("source", "Synthetic tests".into()),
                ("totals_mol_kgw", totals),
                ("temperature_c", 25.0.into()),
                ("activity_model", "davies".into()),
                ("boundary", Value::object([("kind", "closed-dic".into())])),
            ])
        };
        let pure = Water::read(&input(Value::object([])))
            .unwrap()
            .solve()
            .unwrap();
        assert!((pure.log_a[H] + 7.0).abs() < 0.01);
        let mixed = Water::read(&input(Value::object([
            ("Ca", 0.001.into()),
            ("C", 0.002.into()),
            ("Na", 0.02.into()),
            ("Cl", 0.02.into()),
        ])))
        .unwrap()
        .solve()
        .unwrap();
        assert!(mixed.charge.abs() < 1e-12);
        assert!((mixed.totals[C] - 0.002).abs() < 1e-12);
    }
}
