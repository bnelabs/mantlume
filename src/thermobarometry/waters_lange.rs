use super::{Assay, positive_log};
use crate::{
    experiment::{field, fields},
    json::Value,
    numerics::{exp, ln},
    research::bounded,
};

const CITATION: &str = "https://doi.org/10.2138/am-2015-5232";

// Crystal activities used in the Waters–Lange working calibration. Outer
// polynomial variable is the relevant feldspar mole fraction, inner is °C.
const ALBITE: [&[f64]; 5] = [
    &[
        22.74359,
        -0.1537074,
        4.252932e-4,
        -6.178773e-7,
        4.975989e-10,
        -2.106807e-13,
        3.664241e-17,
    ],
    &[
        -0.9465208,
        2.766904e-2,
        -5.510837e-5,
        4.046137e-8,
        -1.038026e-11,
    ],
    &[
        17.479424,
        -0.13902056,
        2.5203154e-4,
        -1.7904633e-7,
        4.5560722e-11,
    ],
    &[
        -35.75847,
        0.2230349,
        -3.813719e-4,
        2.64682e-7,
        -6.683324e-11,
    ],
    &[19.9603, -0.110128, 1.81664e-4, -1.24156e-7, 3.11852e-11],
];
const ANORTHITE: [&[f64]; 5] = [
    &[
        -5.136283,
        3.310392e-2,
        -8.824071e-5,
        1.242399e-7,
        -9.72437e-11,
        4.008407e-14,
        -6.798238e-18,
    ],
    &[
        63.39784,
        -0.3997902,
        1.084872e-3,
        -1.57613e-6,
        1.280331e-9,
        -5.482202e-13,
        9.642821e-17,
    ],
    &[
        -104.25573,
        0.73454132,
        -2.1408319e-3,
        3.3377181e-6,
        -2.8995878e-9,
        1.3185282e-12,
        -2.443527e-16,
    ],
    &[
        -146.951,
        0.811309,
        -1.82716e-3,
        2.00317e-6,
        -1.06298e-9,
        2.19441e-13,
    ],
    &[
        -7.914622,
        5.275448e-2,
        -8.207491e-5,
        4.945054e-8,
        -1.0696e-11,
    ],
];

fn activity(calibration: [&[f64]; 5], t_c: f64, mole_fraction: f64) -> f64 {
    calibration.iter().rev().fold(0.0, |a, coeffs| {
        a * mole_fraction + coeffs.iter().rev().fold(0.0, |b, c| b * t_c + c)
    })
}

fn volume_exchange(t: f64, p_bar: f64) -> f64 {
    let crystal_ab = 100.570 * exp(2.68e-5 * (t - 298.0));
    let crystal_an = 100.610 * exp(1.41e-5 * (t - 298.0));
    let liquid_ab = 112.715 + 0.00382 * (t - 1373.0);
    let liquid_an = 106.300 + 0.003708 * (t - 1673.0);
    let liquid_dv_ab = (0.75 * -1.843
        + 0.125 * (0.685 + 0.0024 * (t - 1673.0))
        + 0.125 * (-2.384 - 0.0035 * (t - 1673.0)))
        * 0.0004;
    let liquid_dv_an =
        (0.5 * -1.906 + 0.25 * -1.665 + 0.25 * (0.295 - 0.00101 * (t - 1673.0))) * 0.0004;
    0.1 * ((liquid_an - crystal_an - liquid_ab + crystal_ab) * (p_bar - 1.0)
        + 0.5 * (liquid_dv_an - 0.0000116 - liquid_dv_ab + 0.0000167) * p_bar.powi(2))
}

fn fusion_gibbs(t: f64, mel: f64, h0: f64, s0: f64, [a, b, c, d]: [f64; 4]) -> f64 {
    let [inv1, inv2, inv3] = [
        t.recip() - mel.recip(),
        t.powi(-2) - mel.powi(-2),
        t.powi(-3) - mel.powi(-3),
    ];
    let h = h0 + a * (t - mel) + 2.0 * b * (t.sqrt() - mel.sqrt()) - c * inv1 - 0.5 * d * inv2;
    let s = s0 + a * ln(t / mel)
        - 2.0 * b * (t.sqrt().recip() - mel.sqrt().recip())
        - 0.5 * c * inv2
        - d * inv3 / 3.0;
    h - t * s
}

pub(in crate::thermobarometry) fn hygrometer(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "Waters–Lange plagioclase hygrometry",
        &[
            "plagioclase_wt_percent",
            "liquid_dry_wt_percent",
            "pressure_gpa",
            "temperature_c",
        ],
    )?;
    let plag = Assay::read(field(input, "plagioclase_wt_percent")?)?;
    let liquid = field(input, "liquid_dry_wt_percent")?;
    let assay = Assay::read(liquid)?;
    let silica_wt = bounded(liquid, "SiO2", 0.0, 100.0)? * 100.0 / assay.mass;
    let t_c = bounded(input, "temperature_c", 700.0, 1300.0)?;
    let t = t_c + 273.15;
    let p_bar = bounded(input, "pressure_gpa", 0.0, 1.2)? * 10_000.0;
    let feldspar = plag.cations[6] + plag.cations[7] + plag.cations[8];
    let an = plag.cations[6] / feldspar;
    let ab = plag.cations[7] / feldspar;
    if !(0.15..=0.95).contains(&an)
        || ab < 0.03
        || (1.0 - an - ab) > 0.15
        || !(45.0..=78.0).contains(&silica_wt)
    {
        return Err("Use a paired plagioclase of An15–95 and a 45–78 wt% SiO₂ dry melt.".into());
    }
    let [si, ti, al, fe, _, mg, ca, na, k, ..] = assay.cations;
    let oxides = [si, ti, 0.5 * (al - k), fe, mg, ca, 0.5 * na, 0.5 * k];
    if oxides[2] <= 0.0 {
        return Err("The Waters–Lange liquid activity requires Al₂O₃ in excess of K₂O.".into());
    }
    let total = oxides.iter().sum::<f64>();
    let [si, _, al, _, _, ca, na, _] = oxides.map(|oxide| oxide / total);
    let liquid_ab = 18.963 * (na * al).sqrt() * si.powi(3);
    let liquid_an = 64.0 * ca * al * si.powi(2);
    let log_k = positive_log(
        activity(ALBITE, t_c, ab) * liquid_an / (activity(ANORTHITE, t_c, an) * liquid_ab),
    )?;
    let an_gibbs = fusion_gibbs(
        t,
        1830.0,
        142406.0,
        77.82,
        [-5.77, 3734.0, 0.0, -317_020_000.0],
    );
    // The calibration's albite entropy coefficient is ten times the enthalpy
    // coefficient in the distributed implementation.
    let ab_gibbs = fusion_gibbs(
        t,
        1373.0,
        64500.0,
        47.0,
        [-35.64, 2415.5, 789280.0, -1_070_640_000.0],
    );
    let entropy_correction = -0.5 * (7_892_800.0 - 789_280.0) * (t.powi(-2) - 1373.0_f64.powi(-2));
    let gibbs = an_gibbs - ab_gibbs + t * entropy_correction;
    let exchange = -log_k - volume_exchange(t, p_bar) / (8.3144 * t) - gibbs / (8.31441 * t);
    let linear: f64 = oxides
        .into_iter()
        .zip([
            -7.8289140199477,
            0.0,
            50.1063951084878,
            -14.114740308799,
            -23.9996276026497,
            15.9003801663855,
            -18.6326909831708,
            -24.0180473651546,
        ])
        .map(|(moles, coefficient)| moles * coefficient / total)
        .sum();
    let water = -17.3204203938587 + 0.389218669342048 * exchange + 29858.8693659695 / t + linear;
    Ok(Value::object([
        ("equation", "waters-lange-2015".into()),
        ("liquid_h2o_wt_percent", water.into()),
        ("published_see_wt_percent", 0.35.into()),
        (
            "within_supported_water_range",
            Value::Bool((0.0..=8.3).contains(&water)),
        ),
        ("anorthite_fraction", an.into()),
        ("albite_fraction", ab.into()),
        ("citation_url", CITATION.into()),
    ]))
}
