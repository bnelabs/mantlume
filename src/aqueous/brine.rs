//! Carbonate-free Na–Ca–Mg–Cl–SO₄ brines with Pitzer interactions at 25 °C.

use crate::{
    experiment::{field, fields, label},
    json::Value,
    numerics::{exp, ln, ln_1p},
    research::{bounded, receipt},
    science::{analytical_log_k, bisect},
};

const SPECIES_COUNT: usize = 9;
const LABELS: [&str; SPECIES_COUNT] = [
    "Na+", "Ca+2", "Mg+2", "Cl-", "SO4-2", "H+", "OH-", "HSO4-", "MgOH+",
];
const Z: [f64; SPECIES_COUNT] = [1.0, 2.0, 2.0, -1.0, -2.0, 1.0, -1.0, -1.0, 1.0];
const APHI: f64 = 0.3915;
const B: f64 = 1.2;
// 25 °C interaction constants for the specified subsystems in PHREEQC 3.8.6 pitzer.dat.
const BINARY: [(usize, usize, [f64; 4]); 15] = [
    (0, 3, [0.07534, 0.2769, 0.0, 0.00148]),
    (0, 4, [0.0273, 0.956, 0.0, 0.003418]),
    (0, 6, [0.0864, 0.253, 0.0, 0.0044]),
    (0, 7, [0.0454, 0.398, 0.0, 0.0]),
    (1, 3, [0.3159, 1.614, -1.13, 0.00014]),
    (1, 4, [0.0, 3.546, -59.3, 0.114]),
    (1, 6, [-0.1747, -0.2303, -5.72, 0.0]),
    (1, 7, [0.2145, 2.53, 0.0, 0.0]),
    (2, 3, [0.351, 1.65, 0.0, 0.00651]),
    (2, 4, [0.2135, 3.367, -32.45, 0.02875]),
    (2, 7, [0.4746, 1.729, 0.0, 0.0]),
    (3, 5, [0.1775, 0.2945, 0.0, 0.0008]),
    (4, 5, [0.0298, 0.0, 0.0, 0.0438]),
    (5, 7, [0.2065, 0.5556, 0.0, 0.0]),
    (3, 8, [-0.1, 1.658, 0.0, 0.0]),
];

const THETA: [(usize, usize, f64); 10] = [
    (0, 1, 0.0922),
    (0, 2, 0.07),
    (0, 5, 0.036),
    (1, 2, 0.007),
    (1, 5, 0.092),
    (2, 5, 0.1),
    (3, 4, 0.03),
    (3, 6, -0.05),
    (3, 7, -0.006),
    (4, 6, -0.013),
];

const PSI: [(usize, usize, usize, f64); 21] = [
    (0, 1, 3, -0.0148),
    (0, 1, 4, -0.055),
    (0, 2, 3, -0.012),
    (0, 2, 4, -0.015),
    (0, 3, 5, -0.004),
    (0, 3, 6, -0.006),
    (0, 3, 7, -0.006),
    (0, 4, 6, -0.009),
    (0, 4, 7, -0.0094),
    (0, 5, 7, -0.0129),
    (1, 2, 3, -0.012),
    (1, 2, 4, 0.024),
    (1, 3, 4, -0.122),
    (1, 3, 5, -0.015),
    (1, 3, 6, -0.025),
    (2, 3, 4, -0.008),
    (2, 3, 5, -0.011),
    (2, 4, 7, -0.0425),
    (2, 5, 7, -0.0178),
    (3, 5, 7, 0.013),
    (2, 3, 8, 0.028),
];

fn g(x: f64) -> f64 {
    if x < 1e-3 {
        1.0 + x * (-2.0 / 3.0 + x * (0.25 - x / 15.0))
    } else {
        2.0 * (1.0 - (1.0 + x) * exp(-x)) / (x * x)
    }
}

fn j(x: f64) -> f64 {
    let multiplier = exp(-0.7237 * ln(x) - 0.012 * exp(0.528 * ln(x)));
    x / (4.0 + 4.581 * multiplier)
}

fn mixing(z1: f64, z2: f64, ionic: f64) -> f64 {
    let k = 6.0 * APHI * ionic.sqrt();
    z1 * z2 / (4.0 * ionic) * (j(k * z1 * z2) - 0.5 * j(k * z1 * z1) - 0.5 * j(k * z2 * z2))
}

fn virial(m: &[f64; SPECIES_COUNT]) -> ([f64; SPECIES_COUNT], f64, f64) {
    let ionic = 0.5 * m.iter().zip(Z).map(|(m, z)| m * z * z).sum::<f64>();
    let strength = ionic.max(1e-15);
    let root = strength.sqrt();
    let total = m.iter().sum::<f64>();
    let absolute = m.iter().zip(Z).map(|(m, z)| m * z.abs()).sum::<f64>();
    let mut correction = -APHI * (root / (1.0 + B * root) + 2.0 * ln_1p(B * root) / B);
    let mut osmotic = -APHI * strength * root / (1.0 + B * root);
    let mut c_total = 0.0;
    let mut gamma = [0.0; SPECIES_COUNT];
    for (a, b, [b0, b1, b2, c0]) in BINARY {
        if m[a] + m[b] == 0.0 {
            continue;
        }
        let product = m[a] * m[b];
        let equal_divalent = Z[a].abs() == 2.0 && Z[b].abs() == 2.0;
        let x = if equal_divalent {
            1.4 * root
        } else {
            2.0 * root
        };
        let y = 12.0 * root;
        let (gx, gy) = (g(x), g(y));
        let (ex, ey) = (exp(-x), exp(-y));
        let c = c0 / (2.0 * (Z[a] * Z[b]).abs().sqrt());
        let pair = 2.0 * (b0 + b1 * gx + b2 * gy) + absolute * c;
        gamma[a] += pair * m[b];
        gamma[b] += pair * m[a];
        correction += product * (b1 * (ex - gx) + b2 * (ey - gy)) / strength;
        osmotic += product * (b0 + b1 * ex + b2 * ey + absolute * c);
        c_total += product * c;
    }
    for (a, b, theta) in THETA {
        gamma[a] += 2.0 * theta * m[b];
        gamma[b] += 2.0 * theta * m[a];
        osmotic += m[a] * m[b] * theta;
    }
    for a in 0..Z.len() {
        for b in a + 1..Z.len() {
            if Z[a] * Z[b] <= 0.0 || Z[a] == Z[b] || m[a] + m[b] == 0.0 {
                continue;
            }
            let value = mixing(Z[a], Z[b], strength);
            let h = strength * 1e-4;
            let derivative =
                (mixing(Z[a], Z[b], strength + h) - mixing(Z[a], Z[b], strength - h)) / (2.0 * h);
            gamma[a] += 2.0 * m[b] * value;
            gamma[b] += 2.0 * m[a] * value;
            correction += m[a] * m[b] * derivative;
            osmotic += m[a] * m[b] * (value + strength * derivative);
        }
    }
    for (a, b, c, psi) in PSI {
        gamma[a] += m[b] * m[c] * psi;
        gamma[b] += m[a] * m[c] * psi;
        gamma[c] += m[a] * m[b] * psi;
        osmotic += m[a] * m[b] * m[c] * psi;
    }
    for (g, z) in gamma.iter_mut().zip(Z) {
        *g += z * z * correction + z.abs() * c_total;
    }
    let log_water = -0.01801528 * (total + 2.0 * osmotic);
    (gamma, log_water, ionic)
}

pub(super) struct PitzerSummary {
    pub(super) ionic_strength: f64,
    pub(super) water_activity: f64,
    pub(super) log10_gamma_na: f64,
    pub(super) log10_gamma_ca: f64,
    pub(super) log10_gamma_mg: f64,
    pub(super) log10_gamma_cl: f64,
    pub(super) log10_gamma_so4: f64,
    pub(super) log10_gamma_h: f64,
    pub(super) log10_gamma_oh: f64,
    pub(super) log10_gamma_hco3: f64,
    pub(super) log10_gamma_co3: f64,
}

const CARB_SPECIES: usize = 11;
const CARB_Z: [f64; CARB_SPECIES] = [1.0, 2.0, 2.0, -1.0, -2.0, 1.0, -1.0, -1.0, 1.0, -1.0, -2.0];
const CARB_BINARY: [(usize, usize, [f64; 4]); 19] = [
    (0, 3, [0.07534, 0.2769, 0.0, 0.00148]),
    (0, 4, [0.0273, 0.956, 0.0, 0.003418]),
    (0, 6, [0.0864, 0.253, 0.0, 0.0044]),
    (0, 7, [0.0454, 0.398, 0.0, 0.0]),
    (1, 3, [0.3159, 1.614, -1.13, 0.00014]),
    (1, 4, [0.0, 3.546, -59.3, 0.114]),
    (1, 6, [-0.1747, -0.2303, -5.72, 0.0]),
    (1, 7, [0.2145, 2.53, 0.0, 0.0]),
    (2, 3, [0.351, 1.65, 0.0, 0.00651]),
    (2, 4, [0.2135, 3.367, -32.45, 0.02875]),
    (2, 7, [0.4746, 1.729, 0.0, 0.0]),
    (3, 5, [0.1775, 0.2945, 0.0, 0.0008]),
    (4, 5, [0.0298, 0.0, 0.0, 0.0438]),
    (5, 7, [0.2065, 0.5556, 0.0, 0.0]),
    (3, 8, [-0.1, 1.658, 0.0, 0.0]),
    // PHREEQC 3.8.6 pitzer.dat 25 °C carbonate virial parameters (Harvie et al. 1984)
    (0, 9, [0.028, 0.044, 0.0, 0.0]),
    (0, 10, [0.0362, 1.51, 0.0, 0.0052]),
    (1, 9, [0.4, 2.977, 0.0, 0.0]),
    (2, 9, [0.329, 0.6072, 0.0, 0.0]),
];
const CARB_THETA: [(usize, usize, f64); 14] = [
    (0, 1, 0.0922),
    (0, 2, 0.07),
    (0, 5, 0.036),
    (1, 2, 0.007),
    (1, 5, 0.092),
    (2, 5, 0.1),
    (3, 4, 0.03),
    (3, 6, -0.05),
    (3, 7, -0.006),
    (4, 6, -0.013),
    (3, 9, 0.0359),
    (3, 10, -0.02),
    (4, 9, 0.01),
    (4, 10, 0.02),
];

/// Evaluates Pitzer single-ion activity coefficients and water activity at ~25 °C
/// for Na–Ca–Mg–Cl–SO4–HCO3–CO3 solutions (PHREEQC pitzer.dat parameters).
#[allow(clippy::too_many_arguments)]
pub(super) fn pitzer_activity_coefficients(
    m_na: f64,
    m_ca: f64,
    m_mg: f64,
    m_cl: f64,
    m_so4: f64,
    m_h: f64,
    m_oh: f64,
    m_hco3: f64,
    m_co3: f64,
) -> PitzerSummary {
    let m = [
        m_na.max(0.0),
        m_ca.max(0.0),
        m_mg.max(0.0),
        m_cl.max(0.0),
        m_so4.max(0.0),
        m_h.max(0.0),
        m_oh.max(0.0),
        0.0,
        0.0,
        m_hco3.max(0.0),
        m_co3.max(0.0),
    ];
    let ionic = 0.5 * m.iter().zip(CARB_Z).map(|(mi, z)| mi * z * z).sum::<f64>();
    let strength = ionic.max(1e-15);
    let root = strength.sqrt();
    let total = m.iter().sum::<f64>();
    let absolute = m
        .iter()
        .zip(CARB_Z)
        .map(|(mi, z)| mi * z.abs())
        .sum::<f64>();
    let mut correction = -APHI * (root / (1.0 + B * root) + 2.0 * ln_1p(B * root) / B);
    let mut osmotic = -APHI * strength * root / (1.0 + B * root);
    let mut c_total = 0.0;
    let mut gamma = [0.0; CARB_SPECIES];
    for (a, b, [b0, b1, b2, c0]) in CARB_BINARY {
        if m[a] + m[b] == 0.0 {
            continue;
        }
        let product = m[a] * m[b];
        let equal_divalent = CARB_Z[a].abs() == 2.0 && CARB_Z[b].abs() == 2.0;
        let x = if equal_divalent {
            1.4 * root
        } else {
            2.0 * root
        };
        let y = 12.0 * root;
        let (gx, gy) = (g(x), g(y));
        let (ex, ey) = (exp(-x), exp(-y));
        let c = c0 / (2.0 * (CARB_Z[a] * CARB_Z[b]).abs().sqrt());
        let pair = 2.0 * (b0 + b1 * gx + b2 * gy) + absolute * c;
        gamma[a] += pair * m[b];
        gamma[b] += pair * m[a];
        correction += product * (b1 * (ex - gx) + b2 * (ey - gy)) / strength;
        osmotic += product * (b0 + b1 * ex + b2 * ey + absolute * c);
        c_total += product * c;
    }
    for (a, b, theta) in CARB_THETA {
        gamma[a] += 2.0 * theta * m[b];
        gamma[b] += 2.0 * theta * m[a];
        osmotic += m[a] * m[b] * theta;
    }
    for a in 0..CARB_Z.len() {
        for b in a + 1..CARB_Z.len() {
            if CARB_Z[a] * CARB_Z[b] <= 0.0 || CARB_Z[a] == CARB_Z[b] || m[a] + m[b] == 0.0 {
                continue;
            }
            let value = mixing(CARB_Z[a], CARB_Z[b], strength);
            let h = strength * 1e-4;
            let derivative = (mixing(CARB_Z[a], CARB_Z[b], strength + h)
                - mixing(CARB_Z[a], CARB_Z[b], strength - h))
                / (2.0 * h);
            gamma[a] += 2.0 * m[b] * value;
            gamma[b] += 2.0 * m[a] * value;
            correction += m[a] * m[b] * derivative;
            osmotic += m[a] * m[b] * (value + strength * derivative);
        }
    }
    for (a, b, c, psi) in PSI {
        gamma[a] += m[b] * m[c] * psi;
        gamma[b] += m[a] * m[c] * psi;
        gamma[c] += m[a] * m[b] * psi;
        osmotic += m[a] * m[b] * m[c] * psi;
    }
    for (g_i, z) in gamma.iter_mut().zip(CARB_Z) {
        *g_i += z * z * correction + z.abs() * c_total;
    }
    let ln10 = std::f64::consts::LN_10;
    let log_water = -0.01801528 * (total + 2.0 * osmotic);
    PitzerSummary {
        ionic_strength: ionic,
        water_activity: exp(log_water),
        log10_gamma_na: gamma[0] / ln10,
        log10_gamma_ca: gamma[1] / ln10,
        log10_gamma_mg: gamma[2] / ln10,
        log10_gamma_cl: gamma[3] / ln10,
        log10_gamma_so4: gamma[4] / ln10,
        log10_gamma_h: gamma[5] / ln10,
        log10_gamma_oh: gamma[6] / ln10,
        log10_gamma_hco3: gamma[9] / ln10,
        log10_gamma_co3: gamma[10] / ln10,
    }
}

pub(super) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Pitzer brine",
        &[
            "source",
            "totals_mol_kgw",
            "temperature_c",
            "activity_model",
            "boundary",
        ],
    )?;
    label(request, "source")?;
    bounded(request, "temperature_c", 25.0, 25.0)?;
    let boundary = field(request, "boundary")?;
    fields(boundary, "closed brine boundary", &["kind"])?;
    if label(boundary, "kind")? != "closed-dic" {
        return Err("Use a closed, carbonate-free boundary for this Pitzer calibration.".into());
    }
    let input = field(request, "totals_mol_kgw")?;
    let ions = ["Na", "Ca", "Mg", "Cl", "S"];
    fields(input, "Na–Ca–Mg–Cl–SO₄ brine totals", &ions)?;
    let mut m = [0.0; SPECIES_COUNT];
    for (i, key) in ions.iter().enumerate() {
        if input.get(key).is_some() {
            m[i] = bounded(input, key, 0.0, 6.0)?;
        }
    }
    let magnesium = m[2];
    let sulfate = m[4];
    let background = m[0] + 2.0 * m[1] + 2.0 * m[2] - m[3] - 2.0 * sulfate;
    let kw = std::f64::consts::LN_10
        * analytical_log_k(
            298.15,
            [
                293.29227,
                0.1360833,
                -10576.913,
                -123.73158,
                0.0,
                -6.996455e-5,
            ],
        );
    let khs = std::f64::consts::LN_10
        * analytical_log_k(298.15, [-56.889, 0.006473, 2307.9, 19.8858, 0.0, 0.0]);
    let kmgoh = -11.809 * std::f64::consts::LN_10;
    let mut converged = false;
    for _ in 0..128 {
        let (gamma, water, ionic) = virial(&m);
        if ionic > 6.0 + 1e-8 {
            return Err("The brine exceeds 6 mol/kg water ionic strength.".into());
        }
        let species = |h: f64| {
            let proton = exp(h - gamma[5]);
            let hydroxide = exp(kw + water - h - gamma[6]);
            let bisulfate_ratio = exp(khs + h + gamma[4] - gamma[7]);
            let magnesium_hydrolysis_ratio = exp(kmgoh + water - h + gamma[2] - gamma[8]);
            [
                proton,
                hydroxide,
                sulfate * bisulfate_ratio / (1.0 + bisulfate_ratio),
                magnesium * magnesium_hydrolysis_ratio / (1.0 + magnesium_hydrolysis_ratio),
            ]
        };
        let charge = |h| {
            let [proton, hydroxide, bisulfate, magnesium_hydrolysis] = species(h);
            background + proton - hydroxide + bisulfate - magnesium_hydrolysis
        };
        let h = bisect(
            -11.0 * std::f64::consts::LN_10,
            -3.0 * std::f64::consts::LN_10,
            charge,
        );
        let target = species(h);
        let change = m[5..]
            .iter()
            .zip(target)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        for (x, new) in m[5..].iter_mut().zip(target) {
            *x += 0.7 * (new - *x);
        }
        m[2] = magnesium - m[8];
        m[4] = sulfate - m[7];
        if change < 2e-15 {
            if charge(h).abs() > 9e-13 {
                return Err("The specified salts do not reach charge balance within pH 3–11 for this calibration.".into());
            }
            converged = true;
            break;
        }
    }
    if !converged {
        return Err("Pitzer activity and charge iterations did not converge.".into());
    }
    let (gamma, water, ionic) = virial(&m);
    let log_act = std::array::from_fn::<_, SPECIES_COUNT, _>(|i| {
        if m[i] > 0.0 {
            (ln(m[i]) + gamma[i]) / std::f64::consts::LN_10
        } else {
            f64::NEG_INFINITY
        }
    });
    let rows = LABELS
        .into_iter()
        .enumerate()
        .filter(|&(i, _)| m[i] > 0.0)
        .map(|(i, name)| {
            Value::object([
                ("species", name.into()),
                ("mol_kgw", m[i].into()),
                ("log10_activity", log_act[i].into()),
            ])
        })
        .collect();
    let charge = m.iter().zip(Z).map(|(m, z)| m * z).sum::<f64>();
    if charge.abs() > 1e-12 {
        return Err("The solution fails the charge-balance tolerance.".into());
    }
    let calc_index = |iap: f64, parameters| {
        if iap.is_finite() {
            (iap - analytical_log_k(298.15, parameters)).into()
        } else {
            Value::Null
        }
    };
    let [na, ca, _, cl, so4, h, _, _, _] = log_act;
    let log_water = water / std::f64::consts::LN_10;
    let minerals = Value::object([
        (
            "gypsum",
            calc_index(
                ca + so4 + 2.0 * log_water,
                [82.381, 0.0, -3804.5, -29.9952, 0.0, 0.0],
            ),
        ),
        (
            "anhydrite",
            calc_index(ca + so4, [5.009, -0.0221, -796.4, 0.0, 0.0, 0.0]),
        ),
        (
            "halite",
            calc_index(
                na + cl,
                [159.605, 0.084294, -3975.6, -66.857, 0.0, -4.9364e-5],
            ),
        ),
    ]);
    let scope = concat!(
        "25 °C Na–Ca–Mg–Cl–SO₄ brines with H⁺, OH⁻, HSO₄⁻ and MgOH⁺. ",
        "The Pitzer solvent activity uses unscaled single-ion activities. ",
        "Carbonate, redox and additional solutes require the dilute-water model."
    );
    Ok(receipt(
        super::speciation::FORMAT,
        request,
        Value::object([
            ("ph", (-h).into()),
            ("ionic_strength_mol_kgw", ionic.into()),
            ("water_activity", exp(water).into()),
            ("electroneutrality_residual_eq_kgw", charge.into()),
            ("species", Value::Array(rows)),
            ("saturation_indices", minerals),
            (
                "reference",
                "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/pitzer.dat".into(),
            ),
            ("scope", scope.into()),
        ]),
    ))
}
