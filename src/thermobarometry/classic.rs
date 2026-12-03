use super::Assay;
use crate::{
    experiment::{field, fields},
    json::Value,
    numerics::ln,
    research::bounded,
};

const PUTIRKA: &str = "https://doi.org/10.2138/rmg.2008.69.3";

fn pressure(equation: &str, pressure_kbar: f64, standard_error_kbar: f64) -> Value {
    Value::object([
        ("equation", equation.into()),
        ("pressure_gpa", (pressure_kbar / 10.0).into()),
        ("published_see_gpa", (standard_error_kbar / 10.0).into()),
        (
            "within_supported_pressure_range",
            Value::Bool((0.0..=50.0).contains(&pressure_kbar)),
        ),
    ])
}

fn positive_log(value: f64) -> Result<f64, String> {
    if value.is_finite() && value > 0.0 {
        Ok(ln(value))
    } else {
        Err("The selected equation needs positive activity or component ratios.".into())
    }
}

pub(super) fn clinopyroxene(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "clinopyroxene thermobarometry",
        &["clinopyroxene_wt_percent", "temperature_c", "liquid"],
    )?;
    let mineral = Assay::read(field(input, "clinopyroxene_wt_percent")?)?;
    let [si, _, al, fe, _, mg, ca, na, _, cr, ..] =
        mineral.cations.map(|x| x * 6.0 / mineral.oxygen);
    let total = mineral.cations.iter().sum::<f64>() * 6.0 / mineral.oxygen;
    if !(3.92..=4.08).contains(&total)
        || !(0.2..=1.1).contains(&ca)
        || !(1.6..=2.05).contains(&si)
        || mg <= 0.0
    {
        return Err(
            "Provide a calcic clinopyroxene analysis near four cations per six oxygens.".into(),
        );
    }
    let t = bounded(input, "temperature_c", 650.0, 1700.0)? + 273.15;
    let al_iv = 2.0 - si;
    let al_vi = (al - al_iv).max(0.0);
    let jd = na.min(al_vi);
    let cats = al_vi - jd;
    let cati = ((al_iv - cats) * 0.5).max(0.0);
    let dihd = (ca - cats - cati - 0.5 * cr).max(0.0);
    let enfs = 0.5 * (fe + mg - dihd);
    let p32a = if let Ok(log_al) = positive_log(al_vi) {
        let p = 3205.0 - 5.62 * mg + 83.2 * na + 68.2 * dihd + 2.52 * log_al - 51.1 * dihd * dihd
            + 34.8 * enfs * enfs
            + 0.384 * t
            - 518.0 * ln(t);
        pressure("putirka-2008-eq32a", p, 3.1)
    } else if input.get("liquid").is_some() {
        Value::Null
    } else {
        return Err("Equation 32a requires positive octahedral Al.".into());
    };
    let mut result = vec![
        ("cpx_only_eq32a", p32a),
        ("cpx_cation_total_per_six_oxygens", total.into()),
        ("al_vi_apfu", al_vi.into()),
        ("jadeite", jd.into()),
        ("calcium_tschermak", cats.into()),
        ("diopside_hedenbergite", dihd.into()),
        ("enstatite_ferrosilite", enfs.into()),
        ("citation_url", PUTIRKA.into()),
    ];
    if let Some(row) = input.get("liquid") {
        fields(
            row,
            "clinopyroxene-liquid pair",
            &[
                "dry_wt_percent",
                "pressure_gpa",
                "h2o_wt_percent",
                "fe3_fraction",
            ],
        )?;
        let liquid = Assay::read(field(row, "dry_wt_percent")?)?;
        let [xsi, xti, xal, xfe, _, xmg, xca, xna, xk, ..] = liquid.fractions();
        let p = bounded(row, "pressure_gpa", 0.0, 5.0)? * 10.0;
        let water = bounded(row, "h2o_wt_percent", 0.0, 15.0)?;
        let ferric = bounded(row, "fe3_fraction", 0.0, 0.8)?;
        let mg_number = xmg / (xmg + xfe);
        let lk_jd = positive_log(jd / (xna * xal * xsi * xsi))?;
        let lk_exchange = positive_log(jd * xca * (xfe + xmg) / (dihd * xna * xal))?;
        let pressure_30 = -48.7 + 271.3 * t / 1e4 + 31.96 * t / 1e4 * lk_jd
            - 8.2 * positive_log(xfe)?
            + 4.6 * positive_log(xmg)?
            - 0.96 * positive_log(xk)?
            - 2.2 * positive_log(dihd)?
            - 31.0 * mg_number
            + 56.2 * (xna + xk)
            + 0.76 * water;
        let pressure_32c = -57.9 + 0.0475 * t - 40.6 * xfe - 47.7 * cats + 0.67 * water
            - 153.0 * xca * xsi
            + 6.89 * al / xal;
        let temperature = 1e4
            / (7.53 + 0.07 * water
                - 1.1 * mg_number
                - 14.9 * xca * xsi
                - 0.08 * positive_log(xti)?
                - 3.62 * (xna + xk)
                - 0.18 * positive_log(enfs)?
                - 0.14 * lk_exchange
                - 0.027 * p)
            - 273.15;
        let kd = (fe / mg) / ((1.0 - ferric) * xfe / xmg);
        result.extend([
            (
                "liquid_eq30",
                pressure("putirka-2008-eq30", pressure_30, 3.6),
            ),
            (
                "liquid_eq32c",
                pressure("putirka-2008-eq32c", pressure_32c, 5.0),
            ),
            (
                "liquid_eq33",
                Value::object([
                    ("equation", "putirka-2008-eq33".into()),
                    ("temperature_c", temperature.into()),
                    ("published_see_c", 45.0.into()),
                    (
                        "within_supported_temperature_range",
                        Value::Bool((650.0..=1700.0).contains(&temperature)),
                    ),
                ]),
            ),
            ("fe_mg_kd_cpx_melt", kd.into()),
            (
                "fe_mg_exchange_screen_pass",
                Value::Bool((0.20..=0.36).contains(&kd)),
            ),
        ]);
    }
    Ok(Value::object(result))
}

pub(super) fn plagioclase(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "plagioclase-liquid thermometry",
        &[
            "plagioclase_wt_percent",
            "liquid_dry_wt_percent",
            "pressure_gpa",
            "liquid_h2o_wt_percent",
        ],
    )?;
    let plag = Assay::read(field(input, "plagioclase_wt_percent")?)?;
    let liquid = Assay::read(field(input, "liquid_dry_wt_percent")?)?;
    let [si, _, al, _, _, _, ca, ..] = liquid.fractions();
    let feldspar = plag.cations[6] + plag.cations[7] + plag.cations[8];
    let an = plag.cations[6] / feldspar;
    let ab = plag.cations[7] / feldspar;
    if !(0.05..=0.95).contains(&an) || ab < 0.03 || (1.0 - an - ab) > 0.15 {
        return Err("Use a plagioclase with measurable anorthite and albite components.".into());
    }
    let p = bounded(input, "pressure_gpa", 0.0, 3.0)? * 10.0;
    let water = bounded(input, "liquid_h2o_wt_percent", 0.0, 15.0)?;
    let exchange = positive_log(an / (si * si * al * al * ca))?;
    let temperature = 1e4
        / (6.12 + 0.257 * exchange - 3.166 * ca - 3.137 * al / (al + si) + 1.216 * ab * ab
            - 0.02475 * p
            + 0.2166 * water)
        - 273.15;
    Ok(Value::object([
        ("equation", "putirka-2008-eq23".into()),
        ("temperature_c", temperature.into()),
        ("published_see_c", 43.0.into()),
        (
            "within_supported_temperature_range",
            Value::Bool((650.0..=1500.0).contains(&temperature)),
        ),
        ("anorthite_fraction", an.into()),
        ("albite_fraction", ab.into()),
        ("citation_url", PUTIRKA.into()),
    ]))
}

#[path = "waters_lange.rs"]
mod waters_lange;

pub(super) use waters_lange::hygrometer;
