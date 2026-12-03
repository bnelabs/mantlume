//! Radiogenic Sr-Nd-Pb isotope systems, Stacey-Kramers Pb evolution, binary hyperbolic mixing,
//! DePaolo (1981) isotopic AFC (coupled to magma.rs), and York (2004) correlated-error isochrons.

use super::{ISOCHRON_FORMAT, RADIOGENIC_FORMAT, bisect, padded_range, xml_escape};
use crate::experiment::{field, fields, label, list};
use crate::geochronology::{YorkPoint, york_detailed};
use crate::json::Value;
use crate::magma::remaining_element;
use crate::numerics::{chi_square_tail, exp, exp_m1};
use crate::research::{bounded, receipt};
use std::collections::BTreeSet;
use std::fmt::Write as _;

const LAMBDA_RB87_VILLA_PER_MA: f64 = 1.3972e-5;
const LAMBDA_RB87_SJ77_PER_MA: f64 = 1.42e-5;
const LAMBDA_SM147_PER_MA: f64 = 6.54e-6;
const LAMBDA_LU176_PER_MA: f64 = 1.867e-5;

const CHUR_BOUVIER_ND143_144: f64 = 0.512630;
const CHUR_BOUVIER_SM147_144: f64 = 0.1960;
const CHUR_JW80_ND143_144: f64 = 0.512638;
const CHUR_JW80_SM147_144: f64 = 0.1967;

const DM_GOLDSTEIN_ND143_144: f64 = 0.51315;
const DM_GOLDSTEIN_SM147_144: f64 = 0.2137;

// Stacey & Kramers (1975) two-stage terrestrial Pb evolution constants
const SK_T0_MA: f64 = 4570.0;
const SK_T1_MA: f64 = 3700.0;
const SK_LAMBDA_238: f64 = 1.55125e-4;
const SK_LAMBDA_235: f64 = 9.8485e-4;
const SK_LAMBDA_232: f64 = 4.9475e-5;
const SK_U238_U235: f64 = 137.88;
const SK_STAGE1_PB64: f64 = 9.307;
const SK_STAGE1_PB74: f64 = 10.294;
const SK_STAGE1_PB84: f64 = 29.476;
const SK_STAGE1_MU1: f64 = 7.192;
const SK_STAGE1_W1: f64 = 32.208;
const SK_STAGE2_PB64: f64 = 11.152;
const SK_STAGE2_PB74: f64 = 12.998;
const SK_STAGE2_PB84: f64 = 31.230;
const SK_STAGE2_MU2: f64 = 9.735;
const SK_STAGE2_W2: f64 = 36.837;

fn rb_decay_constant(model: &str) -> Result<(f64, &'static str), String> {
    match model {
        "villa-2015" => Ok((
            LAMBDA_RB87_VILLA_PER_MA,
            "Villa et al. (2015), Geochim. Cosmochim. Acta 164, 382-385 (lambda87 = 1.3972e-11/yr)",
        )),
        "steiger-jager-1977" => Ok((
            LAMBDA_RB87_SJ77_PER_MA,
            "Steiger & Jager (1977), Earth Planet. Sci. Lett. 36, 359-362 (lambda87 = 1.42e-11/yr)",
        )),
        _ => Err(format!(
            "Unknown rb_decay_model '{model}'. Choose villa-2015 or steiger-jager-1977."
        )),
    }
}

fn chur_constants(model: &str) -> Result<(f64, f64, &'static str), String> {
    match model {
        "bouvier-2008" => Ok((
            CHUR_BOUVIER_ND143_144,
            CHUR_BOUVIER_SM147_144,
            "Bouvier et al. (2008), Earth Planet. Sci. Lett. 273, 48-57",
        )),
        "jacobsen-wasserburg-1980" => Ok((
            CHUR_JW80_ND143_144,
            CHUR_JW80_SM147_144,
            "Jacobsen & Wasserburg (1980), Earth Planet. Sci. Lett. 50, 139-155",
        )),
        _ => Err(format!(
            "Unknown chur_model '{model}'. Choose bouvier-2008 or jacobsen-wasserburg-1980."
        )),
    }
}

fn stacey_kramers_at(age_ma: f64) -> (f64, f64, f64, &'static str) {
    if age_ma > SK_T1_MA {
        let e238 = exp(SK_LAMBDA_238 * SK_T0_MA) - exp(SK_LAMBDA_238 * age_ma);
        let e235 = exp(SK_LAMBDA_235 * SK_T0_MA) - exp(SK_LAMBDA_235 * age_ma);
        let e232 = exp(SK_LAMBDA_232 * SK_T0_MA) - exp(SK_LAMBDA_232 * age_ma);
        (
            SK_STAGE1_PB64 + SK_STAGE1_MU1 * e238,
            SK_STAGE1_PB74 + (SK_STAGE1_MU1 / SK_U238_U235) * e235,
            SK_STAGE1_PB84 + SK_STAGE1_W1 * e232,
            "stage1",
        )
    } else {
        let e238 = exp(SK_LAMBDA_238 * SK_T1_MA) - exp(SK_LAMBDA_238 * age_ma);
        let e235 = exp(SK_LAMBDA_235 * SK_T1_MA) - exp(SK_LAMBDA_235 * age_ma);
        let e232 = exp(SK_LAMBDA_232 * SK_T1_MA) - exp(SK_LAMBDA_232 * age_ma);
        (
            SK_STAGE2_PB64 + SK_STAGE2_MU2 * e238,
            SK_STAGE2_PB74 + (SK_STAGE2_MU2 / SK_U238_U235) * e235,
            SK_STAGE2_PB84 + SK_STAGE2_W2 * e232,
            "stage2",
        )
    }
}

fn sk_pb_pb_slope(age_ma: f64) -> f64 {
    let denom = exp(SK_LAMBDA_238 * SK_T1_MA) - exp(SK_LAMBDA_238 * age_ma);
    if denom.abs() <= 1e-14 {
        return (SK_LAMBDA_235 * exp(SK_LAMBDA_235 * SK_T1_MA))
            / (SK_U238_U235 * SK_LAMBDA_238 * exp(SK_LAMBDA_238 * SK_T1_MA));
    }
    let numer = exp(SK_LAMBDA_235 * SK_T1_MA) - exp(SK_LAMBDA_235 * age_ma);
    numer / (SK_U238_U235 * denom)
}

fn invert_sk_stage2(pb64: f64, pb74: f64, pb84: Option<f64>) -> Option<(f64, f64, Option<f64>)> {
    let da = pb64 - SK_STAGE2_PB64;
    let db = pb74 - SK_STAGE2_PB74;
    if da <= 1e-9 || db <= 1e-9 {
        return None;
    }
    let obs_slope = db / da;
    let s_young = sk_pb_pb_slope(-500.0);
    let s_old = sk_pb_pb_slope(SK_T1_MA - 1e-4);
    if obs_slope < s_young || obs_slope > s_old {
        return None;
    }
    let t_ma = bisect(-500.0, SK_T1_MA - 1e-4, |t| sk_pb_pb_slope(t) - obs_slope);
    let e238 = exp(SK_LAMBDA_238 * SK_T1_MA) - exp(SK_LAMBDA_238 * t_ma);
    let mu2 = da / e238;
    let kappa = pb84.and_then(|g| {
        let e232 = exp(SK_LAMBDA_232 * SK_T1_MA) - exp(SK_LAMBDA_232 * t_ma);
        let w2 = (g - SK_STAGE2_PB84) / e232;
        (mu2 > 0.0).then_some(w2 / mu2)
    });
    Some((t_ma, mu2, kappa))
}

fn chur_at(age_ma: f64, chur0: f64, chur_sm: f64) -> f64 {
    chur0 - chur_sm * exp_m1(LAMBDA_SM147_PER_MA * age_ma)
}

pub(crate) fn analyze_radiogenic(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "radiogenic isotope analysis",
        &[
            "source",
            "rb_decay_model",
            "chur_model",
            "crust_sm_nd",
            "samples",
            "pb_samples",
            "pb_curve_ages_ma",
            "mixing",
            "afc",
        ],
    )?;
    label(request, "source")?;

    let rb_model = request
        .get("rb_decay_model")
        .and_then(Value::text)
        .unwrap_or("villa-2015");
    let (lambda_rb, rb_citation) = rb_decay_constant(rb_model)?;

    let chur_id = request
        .get("chur_model")
        .and_then(Value::text)
        .unwrap_or("bouvier-2008");
    let (chur0, chur_sm, chur_citation) = chur_constants(chur_id)?;

    let crust_sm = request
        .get("crust_sm_nd")
        .map(|_| bounded(request, "crust_sm_nd", 0.01, 0.20))
        .transpose()?
        .unwrap_or(0.118);

    let mut plot_samples: Vec<(f64, f64, String)> = Vec::new();
    let sample_results = if let Some(arr) = request.get("samples") {
        let rows = list(arr, "Sr-Nd samples", 1, 10_000)?;
        let mut ids = BTreeSet::new();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            fields(
                row,
                "Sr-Nd sample",
                &[
                    "id",
                    "age_ma",
                    "sr87_sr86",
                    "rb87_sr86",
                    "nd143_nd144",
                    "sm147_nd144",
                ],
            )?;
            let id = label(row, "id")?;
            if !ids.insert(id) {
                return Err(format!("Duplicate sample id {id}."));
            }
            let age_ma = bounded(row, "age_ma", 0.0, crate::timescale::chart().oldest_ma)?;
            let sr_init = match (row.get("sr87_sr86"), row.get("rb87_sr86")) {
                (Some(_), Some(_)) => {
                    let sr = bounded(row, "sr87_sr86", 0.5, 5.0)?;
                    let rb_sr = bounded(row, "rb87_sr86", 0.0, 500.0)?;
                    Some(sr - rb_sr * exp_m1(lambda_rb * age_ma))
                }
                (Some(_), None) => Some(bounded(row, "sr87_sr86", 0.5, 5.0)?),
                _ => None,
            };

            let mut item = vec![("id", id.into()), ("age_ma", age_ma.into())];
            if let Some(sri) = sr_init {
                item.push(("initial_sr87_sr86", sri.into()));
            }
            if let (Some(_), Some(_)) = (row.get("nd143_nd144"), row.get("sm147_nd144")) {
                let nd = bounded(row, "nd143_nd144", 0.45, 0.55)?;
                let sm_nd = bounded(row, "sm147_nd144", 0.0, 1.0)?;
                let nd_i = nd - sm_nd * exp_m1(LAMBDA_SM147_PER_MA * age_ma);
                let chur_t = chur_at(age_ma, chur0, chur_sm);
                let eps_t = 10_000.0 * (nd_i / chur_t - 1.0);
                let f_sm = sm_nd / chur_sm - 1.0;

                let denom_chur = sm_nd - chur_sm;
                let t_chur = if denom_chur.abs() > 1e-12 {
                    let g = (nd - chur0) / denom_chur;
                    (g > -1.0).then(|| crate::numerics::ln_1p(g) / LAMBDA_SM147_PER_MA)
                } else {
                    None
                };

                let denom_dm = sm_nd - DM_GOLDSTEIN_SM147_144;
                let t_dm = if denom_dm.abs() > 1e-12 {
                    let g = (nd - DM_GOLDSTEIN_ND143_144) / denom_dm;
                    (g > -1.0).then(|| crate::numerics::ln_1p(g) / LAMBDA_SM147_PER_MA)
                } else {
                    None
                };

                let g_t = exp_m1(LAMBDA_SM147_PER_MA * age_ma);
                let denom_dm2 = crust_sm - DM_GOLDSTEIN_SM147_144;
                let g2 = (nd_i + crust_sm * g_t - DM_GOLDSTEIN_ND143_144) / denom_dm2;
                let t_dm2 = (g2 > -1.0 && denom_dm2.abs() > 1e-12)
                    .then(|| crate::numerics::ln_1p(g2) / LAMBDA_SM147_PER_MA);

                let t_ga = age_ma / 1000.0;
                let dm_depaolo_eps = 0.25 * t_ga * t_ga - 3.0 * t_ga + 8.5;

                if let Some(sri) = sr_init {
                    plot_samples.push((sri, eps_t, id.to_owned()));
                }

                item.push(("initial_nd143_nd144", nd_i.into()));
                item.push(("chur_nd143_nd144_t", chur_t.into()));
                item.push(("epsilon_nd_t", eps_t.into()));
                item.push(("f_sm_nd", f_sm.into()));
                item.push(("dm_depaolo_epsilon_t", dm_depaolo_eps.into()));
                item.push(("t_chur_ma", t_chur.map_or(Value::Null, Value::from)));
                item.push(("t_dm_ma", t_dm.map_or(Value::Null, Value::from)));
                item.push(("t_dm2_ma", t_dm2.map_or(Value::Null, Value::from)));
            }
            out.push(Value::object(item));
        }
        Some(out)
    } else {
        None
    };

    let pb_samples = if let Some(arr) = request.get("pb_samples") {
        let rows = list(arr, "Pb samples", 1, 10_000)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            fields(
                row,
                "Pb sample",
                &[
                    "id",
                    "pb206_pb204",
                    "pb207_pb204",
                    "pb208_pb204",
                    "age_ma",
                    "u238_pb204",
                    "th232_pb204",
                ],
            )?;
            let id = label(row, "id")?;
            let pb64 = bounded(row, "pb206_pb204", 5.0, 5000.0)?;
            let pb74 = bounded(row, "pb207_pb204", 5.0, 500.0)?;
            let pb84 = row
                .get("pb208_pb204")
                .map(|_| bounded(row, "pb208_pb204", 10.0, 5000.0))
                .transpose()?;
            let (i64, i74, i84) =
                if let (Some(_), Some(_)) = (row.get("age_ma"), row.get("u238_pb204")) {
                    let age = bounded(row, "age_ma", 0.0, SK_T0_MA)?;
                    let mu = bounded(row, "u238_pb204", 0.0, 1e5)?;
                    let pb64_i = pb64 - mu * exp_m1(SK_LAMBDA_238 * age);
                    let pb74_i = pb74 - (mu / SK_U238_U235) * exp_m1(SK_LAMBDA_235 * age);
                    let pb84_i = if let (Some(g), Some(_)) = (pb84, row.get("th232_pb204")) {
                        let w = bounded(row, "th232_pb204", 0.0, 5e5)?;
                        Some(g - w * exp_m1(SK_LAMBDA_232 * age))
                    } else {
                        pb84
                    };
                    (pb64_i, pb74_i, pb84_i)
                } else {
                    (pb64, pb74, pb84)
                };

            let inv = invert_sk_stage2(i64, i74, i84);
            out.push(Value::object([
                ("id", id.into()),
                ("initial_pb206_pb204", i64.into()),
                ("initial_pb207_pb204", i74.into()),
                ("initial_pb208_pb204", i84.map_or(Value::Null, Value::from)),
                (
                    "sk_model_age_ma",
                    inv.map(|v| v.0).map_or(Value::Null, Value::from),
                ),
                ("sk_mu2", inv.map(|v| v.1).map_or(Value::Null, Value::from)),
                (
                    "sk_kappa_th_u",
                    inv.and_then(|v| v.2).map_or(Value::Null, Value::from),
                ),
            ]));
        }
        Some(out)
    } else {
        None
    };

    let pb_curve = if let Some(arr) = request.get("pb_curve_ages_ma") {
        let ages = list(arr, "Pb evolution curve ages", 1, 500)?;
        let mut pts = Vec::with_capacity(ages.len());
        for a in ages {
            let t = a
                .number()
                .filter(|v| (0.0..=SK_T0_MA).contains(v))
                .ok_or("Pb curve ages must lie in [0, 4570] Ma.")?;
            let (p64, p74, p84, stage) = stacey_kramers_at(t);
            pts.push(Value::object([
                ("age_ma", t.into()),
                ("stage", stage.into()),
                ("pb206_pb204", p64.into()),
                ("pb207_pb204", p74.into()),
                ("pb208_pb204", p84.into()),
            ]));
        }
        Some(pts)
    } else {
        None
    };

    let mut mixing_curve: Vec<(f64, f64)> = Vec::new();
    let mixing_val = if let Some(mix) = request.get("mixing") {
        let val = compute_mixing(mix, chur0, chur_sm, &mut mixing_curve)?;
        Some(val)
    } else {
        None
    };

    let mut afc_curve: Vec<(f64, f64)> = Vec::new();
    let afc_val = if let Some(afc) = request.get("afc") {
        let val = compute_isotopic_afc(afc, chur0, chur_sm, &mut afc_curve)?;
        Some(val)
    } else {
        None
    };

    if sample_results.is_none()
        && pb_samples.is_none()
        && pb_curve.is_none()
        && mixing_val.is_none()
        && afc_val.is_none()
    {
        return Err(
            "Provide at least one of samples, pb_samples, pb_curve_ages_ma, mixing, or afc.".into(),
        );
    }

    let svg = sr_nd_svg(&plot_samples, &mixing_curve, &afc_curve);

    let mut res = vec![
        ("rb_decay_model", rb_model.into()),
        ("rb_decay_constant_per_ma", lambda_rb.into()),
        ("rb_decay_citation", rb_citation.into()),
        ("chur_model", chur_id.into()),
        ("chur_citation", chur_citation.into()),
        (
            "stacey_kramers_citation",
            "Stacey & Kramers (1975), Earth Planet. Sci. Lett. 26, 207-221".into(),
        ),
    ];
    if let Some(items) = sample_results {
        res.push(("samples", Value::Array(items)));
    }
    if let Some(items) = pb_samples {
        res.push(("pb_samples", Value::Array(items)));
    }
    if let Some(items) = pb_curve {
        res.push(("pb_growth_curve", Value::Array(items)));
    }
    if let Some(m) = mixing_val {
        res.push(("mixing", m));
    }
    if let Some(a) = afc_val {
        res.push(("afc", a));
    }
    res.push(("sr_nd_svg", svg.into()));

    Ok(receipt(RADIOGENIC_FORMAT, request, Value::object(res)))
}

struct MixingEndmember {
    sr_ppm: f64,
    sr87_86: f64,
    nd_ppm: f64,
    nd143_144: f64,
}

fn read_endmember(obj: &Value, chur_t: f64) -> Result<MixingEndmember, String> {
    fields(
        obj,
        "mixing endmember",
        &["sr_ppm", "sr87_sr86", "nd_ppm", "nd143_nd144", "epsilon_nd"],
    )?;
    let sr_ppm = bounded(obj, "sr_ppm", 1e-6, 1e6)?;
    let sr87_86 = bounded(obj, "sr87_sr86", 0.5, 5.0)?;
    let nd_ppm = bounded(obj, "nd_ppm", 1e-6, 1e6)?;
    let nd143_144 = if obj.get("nd143_nd144").is_some() {
        bounded(obj, "nd143_nd144", 0.45, 0.55)?
    } else {
        let eps = bounded(obj, "epsilon_nd", -200.0, 200.0)?;
        chur_t * (1.0 + eps / 10_000.0)
    };
    Ok(MixingEndmember {
        sr_ppm,
        sr87_86,
        nd_ppm,
        nd143_144,
    })
}

fn compute_mixing(
    mix: &Value,
    chur0: f64,
    chur_sm: f64,
    curve_out: &mut Vec<(f64, f64)>,
) -> Result<Value, String> {
    fields(
        mix,
        "binary hyperbolic mixing",
        &["endmember_a", "endmember_b", "age_ma", "steps"],
    )?;
    let age_ma = mix
        .get("age_ma")
        .map(|_| bounded(mix, "age_ma", 0.0, crate::timescale::chart().oldest_ma))
        .transpose()?
        .unwrap_or(0.0);
    let chur_t = chur_at(age_ma, chur0, chur_sm);
    let ea = read_endmember(field(mix, "endmember_a")?, chur_t)?;
    let eb = read_endmember(field(mix, "endmember_b")?, chur_t)?;
    let steps = mix
        .get("steps")
        .and_then(Value::u64)
        .map(|n| usize::try_from(n).unwrap_or(21).clamp(2, 201))
        .unwrap_or(21);

    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let f_b = i as f64 / (steps - 1) as f64;
        let f_a = 1.0 - f_b;
        let sr = f_a * ea.sr_ppm + f_b * eb.sr_ppm;
        let sr_r = (f_a * ea.sr_ppm * ea.sr87_86 + f_b * eb.sr_ppm * eb.sr87_86) / sr;
        let nd = f_a * ea.nd_ppm + f_b * eb.nd_ppm;
        let nd_r = (f_a * ea.nd_ppm * ea.nd143_144 + f_b * eb.nd_ppm * eb.nd143_144) / nd;
        let eps = 10_000.0 * (nd_r / chur_t - 1.0);
        curve_out.push((sr_r, eps));
        pts.push(Value::object([
            ("f_b", f_b.into()),
            ("sr_ppm", sr.into()),
            ("sr87_sr86", sr_r.into()),
            ("nd_ppm", nd.into()),
            ("nd143_nd144", nd_r.into()),
            ("epsilon_nd", eps.into()),
        ]));
    }
    Ok(Value::object([
        ("age_ma", age_ma.into()),
        ("points", Value::Array(pts)),
    ]))
}

struct AfcSys {
    c0: f64,
    ca: f64,
    d: f64,
    r0: f64,
    ra: f64,
}

fn read_afc_sys(obj: &Value, is_nd: bool, chur_t: f64) -> Result<AfcSys, String> {
    fields(
        obj,
        "AFC isotope system",
        &[
            "initial_ppm",
            "assimilant_ppm",
            "d",
            "initial_ratio",
            "assimilant_ratio",
            "initial_epsilon",
            "assimilant_epsilon",
        ],
    )?;
    let c0 = bounded(obj, "initial_ppm", 1e-6, 1e6)?;
    let ca = bounded(obj, "assimilant_ppm", 0.0, 1e6)?;
    let d = bounded(obj, "d", 0.0, 500.0)?;
    let r0 = if obj.get("initial_ratio").is_some() {
        bounded(obj, "initial_ratio", 0.1, 10.0)?
    } else if is_nd {
        chur_t * (1.0 + bounded(obj, "initial_epsilon", -200.0, 200.0)? / 10_000.0)
    } else {
        return Err("Provide initial_ratio for AFC system.".into());
    };
    let ra = if obj.get("assimilant_ratio").is_some() {
        bounded(obj, "assimilant_ratio", 0.1, 10.0)?
    } else if is_nd {
        chur_t * (1.0 + bounded(obj, "assimilant_epsilon", -200.0, 200.0)? / 10_000.0)
    } else {
        return Err("Provide assimilant_ratio for AFC system.".into());
    };
    Ok(AfcSys { c0, ca, d, r0, ra })
}

fn compute_isotopic_afc(
    afc: &Value,
    chur0: f64,
    chur_sm: f64,
    curve_out: &mut Vec<(f64, f64)>,
) -> Result<Value, String> {
    fields(
        afc,
        "DePaolo isotopic AFC",
        &[
            "assimilation_to_crystallization_ratio",
            "melt_fractions",
            "steps",
            "age_ma",
            "sr",
            "nd",
        ],
    )?;
    let r = bounded(afc, "assimilation_to_crystallization_ratio", 0.0, 0.999999)?;
    let age_ma = afc
        .get("age_ma")
        .map(|_| bounded(afc, "age_ma", 0.0, crate::timescale::chart().oldest_ma))
        .transpose()?
        .unwrap_or(0.0);
    let chur_t = chur_at(age_ma, chur0, chur_sm);
    let sr = read_afc_sys(field(afc, "sr")?, false, chur_t)?;
    let nd = read_afc_sys(field(afc, "nd")?, true, chur_t)?;

    let f_list: Vec<f64> = if let Some(arr) = afc.get("melt_fractions") {
        list(arr, "melt fractions", 1, 200)?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|f| *f > 0.01 && *f <= 1.0)
                    .ok_or_else(|| "AFC melt_fractions must lie in (0.01, 1.0].".to_owned())
            })
            .collect::<Result<_, _>>()?
    } else {
        let n = afc
            .get("steps")
            .and_then(Value::u64)
            .map(|n| usize::try_from(n).unwrap_or(17).clamp(2, 201))
            .unwrap_or(17);
        (0..n)
            .map(|i| 1.0 - 0.8 * (i as f64 / (n - 1) as f64))
            .collect()
    };

    let mut pts = Vec::with_capacity(f_list.len());
    for f_melt in f_list {
        // F = 1 + (r - 1)*s -> s = (F - 1)/(r - 1)
        let s = (1.0 - f_melt) / (1.0 - r);
        let (sr_c, sr_sol) = remaining_element(sr.c0, sr.ca, sr.d, r, s);
        let (sr_num, _) = remaining_element(sr.c0 * sr.r0, sr.ca * sr.ra, sr.d, r, s);
        let sr_r = sr_num / sr_c;
        let sr_avail = sr.c0 + r * s * sr.ca;
        let sr_closure = sr_c * f_melt + sr_sol - sr_avail;

        let (nd_c, nd_sol) = remaining_element(nd.c0, nd.ca, nd.d, r, s);
        let (nd_num, _) = remaining_element(nd.c0 * nd.r0, nd.ca * nd.ra, nd.d, r, s);
        let nd_r = nd_num / nd_c;
        let nd_avail = nd.c0 + r * s * nd.ca;
        let nd_closure = nd_c * f_melt + nd_sol - nd_avail;
        let eps = 10_000.0 * (nd_r / chur_t - 1.0);

        curve_out.push((sr_r, eps));
        pts.push(Value::object([
            ("f_melt", f_melt.into()),
            ("crystallized_mass_s", s.into()),
            ("sr_ppm", sr_c.into()),
            ("sr87_sr86", sr_r.into()),
            ("nd_ppm", nd_c.into()),
            ("nd143_nd144", nd_r.into()),
            ("epsilon_nd", eps.into()),
            ("closure_residual_sr", sr_closure.into()),
            ("closure_residual_nd", nd_closure.into()),
        ]));
    }

    Ok(Value::object([
        ("assimilation_to_crystallization_ratio", r.into()),
        ("age_ma", age_ma.into()),
        (
            "citation",
            "DePaolo (1981), Earth Planet. Sci. Lett. 53, 189-202".into(),
        ),
        ("points", Value::Array(pts)),
    ]))
}

fn sr_nd_svg(samples: &[(f64, f64, String)], mixing: &[(f64, f64)], afc: &[(f64, f64)]) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let (xmin, xmax) = padded_range(
        samples
            .iter()
            .map(|p| p.0)
            .chain(mixing.iter().map(|p| p.0))
            .chain(afc.iter().map(|p| p.0)),
        (0.702, 0.720),
    );
    let (ymin, ymax) = padded_range(
        samples
            .iter()
            .map(|p| p.1)
            .chain(mixing.iter().map(|p| p.1))
            .chain(afc.iter().map(|p| p.1)),
        (-15.0, 12.0),
    );
    let sx = |x: f64| pad_l + (x - xmin) / (xmax - xmin) * pw;
    let sy = |y: f64| pad_t + ph - (y - ymin) / (ymax - ymin) * ph;

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">Epsilon Nd(t) vs. Initial 87Sr/86Sr</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );

    if ymin < 0.0 && ymax > 0.0 {
        let y0 = sy(0.0);
        let _ = write!(
            out,
            "<line x1=\"{pad_l}\" y1=\"{y0:.2}\" x2=\"{:.2}\" y2=\"{y0:.2}\" stroke=\"#adb5bd\" stroke-width=\"1.0\" stroke-dasharray=\"4,3\"/>",
            pad_l + pw
        );
    }

    for (curve, color, dash) in [(mixing, "#2f6f9f", "4,3"), (afc, "#b34926", "")] {
        if !curve.is_empty() {
            let mut path = String::new();
            for (i, &(x, y)) in curve.iter().enumerate() {
                let cmd = if i == 0 { "M" } else { "L" };
                let _ = write!(path, " {cmd} {:.2} {:.2}", sx(x), sy(y));
            }
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.0\" stroke-dasharray=\"{dash}\"/>",
                path.trim()
            );
        }
    }

    for (x, y, id) in samples {
        let _ = write!(
            out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"4.2\" fill=\"#0d5c75\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>\
             <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#2c3e50\">{}</text>",
            sx(*x),
            sy(*y),
            sx(*x) + 6.0,
            sy(*y) - 4.0,
            xml_escape(id)
        );
    }

    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Initial 87Sr/86Sr</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Epsilon Nd(t)</text>\
         <text x=\"{pad_l}\" y=\"{:.1}\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{xmin:.4}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{xmax:.4}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{ymin:.1}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{ymax:.1}</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
        pad_t + ph + 14.0,
        pad_l + pw,
        pad_t + ph + 14.0,
        pad_l - 6.0,
        pad_t + ph,
        pad_l - 6.0,
        pad_t + 9.0,
    );
    out
}

pub(crate) fn run_york_isochron(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "York (2004) isochron regression",
        &[
            "source",
            "system",
            "uncertainty_level",
            "rb_decay_model",
            "x_label",
            "y_label",
            "points",
        ],
    )?;
    label(request, "source")?;
    let system = request
        .get("system")
        .and_then(Value::text)
        .unwrap_or("generic");
    let level = request
        .get("uncertainty_level")
        .and_then(Value::text)
        .unwrap_or("1sigma");
    let scale_sigma = match level {
        "1sigma" => 1.0,
        "2sigma" => 0.5,
        _ => return Err("uncertainty_level must be '1sigma' or '2sigma'.".into()),
    };
    let rb_model = request
        .get("rb_decay_model")
        .and_then(Value::text)
        .unwrap_or("villa-2015");
    let (lambda_rb, rb_citation) = rb_decay_constant(rb_model)?;

    let raw_pts = list(field(request, "points")?, "York isochron points", 3, 5000)?;
    let mut pts = Vec::with_capacity(raw_pts.len());
    let mut ids = Vec::with_capacity(raw_pts.len());
    for (idx, row) in raw_pts.iter().enumerate() {
        fields(
            row,
            "isochron point",
            &["id", "x", "y", "x_sigma", "y_sigma", "rho"],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("P{}", idx + 1));
        let x = bounded(row, "x", -1e12, 1e12)?;
        let y = bounded(row, "y", -1e12, 1e12)?;
        let sx = bounded(row, "x_sigma", 0.0, 1e12)? * scale_sigma;
        let sy = bounded(row, "y_sigma", 0.0, 1e12)? * scale_sigma;
        let rho = row
            .get("rho")
            .map(|_| bounded(row, "rho", -0.999_999_999, 0.999_999_999))
            .transpose()?
            .unwrap_or(0.0);
        pts.push(YorkPoint {
            x,
            y,
            sigma_x: sx,
            sigma_y: sy,
            rho,
        });
        ids.push(id);
    }

    let details = york_detailed(&pts)?;
    let line = &details.line;
    let dof = pts.len() - 2;
    let mswd = line.chi2 / dof as f64;
    let p_value = chi_square_tail(line.chi2, dof);
    let sigma_b = line.variance_slope.sqrt();
    let sigma_a = line.variance_intercept.sqrt();
    let overdisp = mswd.sqrt();
    let model3_sigma_b = sigma_b * mswd.max(1.0).sqrt();

    let mut point_rows = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let res_y = pts[i].y - (line.intercept + line.slope * pts[i].x);
        let wres = res_y * details.weights[i].sqrt();
        point_rows.push(Value::object([
            ("id", ids[i].as_str().into()),
            ("x", pts[i].x.into()),
            ("y", pts[i].y.into()),
            ("x_1sigma", pts[i].sigma_x.into()),
            ("y_1sigma", pts[i].sigma_y.into()),
            ("rho", pts[i].rho.into()),
            ("adjusted_x", details.adjusted_x[i].into()),
            ("residual_y", res_y.into()),
            ("weighted_residual", wres.into()),
        ]));
    }

    let (xmin, xmax) = padded_range(pts.iter().map(|p| p.x), (0.0, 1.0));
    let mut fit_line = Vec::with_capacity(21);
    for i in 0..21 {
        let fx = xmin + (xmax - xmin) * (i as f64 / 20.0);
        let fy = line.intercept + line.slope * fx;
        let var_y =
            (line.variance_intercept + fx * fx * line.variance_slope + 2.0 * fx * line.covariance)
                .max(0.0);
        fit_line.push(Value::object([
            ("x", fx.into()),
            ("y", fy.into()),
            ("y_1sigma", var_y.sqrt().into()),
        ]));
    }

    let x_lbl = request.get("x_label").and_then(Value::text).unwrap_or("x");
    let y_lbl = request.get("y_label").and_then(Value::text).unwrap_or("y");
    let svg = isochron_svg(&pts, &details, (xmin, xmax), x_lbl, y_lbl, mswd);

    let mut out = vec![
        ("system", system.into()),
        ("slope", line.slope.into()),
        ("slope_1sigma", sigma_b.into()),
        ("slope_2sigma", (2.0 * sigma_b).into()),
        ("model3_slope_1sigma", model3_sigma_b.into()),
        ("intercept", line.intercept.into()),
        ("intercept_1sigma", sigma_a.into()),
        ("intercept_2sigma", (2.0 * sigma_a).into()),
        ("slope_intercept_covariance", line.covariance.into()),
        ("x_bar", details.x_bar.into()),
        ("y_bar", details.y_bar.into()),
        ("chi2", line.chi2.into()),
        ("dof", (dof as f64).into()),
        ("mswd", mswd.into()),
        ("p_value", p_value.into()),
        ("overdispersion_factor", overdisp.into()),
        ("points", Value::Array(point_rows)),
        ("fit_line", Value::Array(fit_line)),
        (
            "citation",
            "York et al. (2004), Am. J. Phys. 72, 367-375".into(),
        ),
        ("isochron_svg", svg.into()),
    ];

    if let Some((lambda, dec_cite)) = match system {
        "rb-sr" => Some((lambda_rb, rb_citation)),
        "sm-nd" => Some((
            LAMBDA_SM147_PER_MA,
            "Lugmair & Marti (1978), Earth Planet. Sci. Lett. 39, 349-357 (lambda147 = 6.54e-12/yr)",
        )),
        "lu-hf" => Some((
            LAMBDA_LU176_PER_MA,
            "Scherer et al. (2001), Science 293, 683-687 (lambda176 = 1.867e-11/yr)",
        )),
        "generic" | "pb-pb" => None,
        _ => {
            return Err(format!(
                "Unknown isochron system '{system}'. Choose generic, rb-sr, sm-nd, lu-hf, or pb-pb."
            ));
        }
    } {
        if line.slope <= -1.0 {
            return Err("Slope <= -1 cannot be converted into a decay age.".into());
        }
        let age_ma = crate::numerics::ln_1p(line.slope) / lambda;
        let age_1s = sigma_b / (lambda * (1.0 + line.slope));
        out.push(("decay_constant_per_ma", lambda.into()));
        out.push(("decay_citation", dec_cite.into()));
        out.push(("age_ma", age_ma.into()));
        out.push(("age_1sigma_ma", age_1s.into()));
        out.push(("age_2sigma_ma", (2.0 * age_1s).into()));
        out.push(("initial_ratio", line.intercept.into()));
        out.push(("initial_ratio_1sigma", sigma_a.into()));
    } else if system == "pb-pb" {
        // Reverse-Pb slope (207Pb/204Pb vs 206Pb/204Pb)
        if line.slope <= 0.0 {
            return Err("Pb-Pb isochron slope must be positive.".into());
        }
        let target = line.slope * SK_U238_U235;
        let pb_ratio = |t: f64| {
            let e35 = exp_m1(SK_LAMBDA_235 * t);
            let e38 = exp_m1(SK_LAMBDA_238 * t);
            if e38.abs() <= 1e-14 {
                SK_LAMBDA_235 / SK_LAMBDA_238
            } else {
                e35 / e38
            }
        };
        if target >= pb_ratio(0.0) && target <= pb_ratio(4600.0) {
            let age_ma = bisect(0.0, 4600.0, |t| pb_ratio(t) - target);
            let d_t = 0.01;
            let dr = (pb_ratio(age_ma + d_t) - pb_ratio((age_ma - d_t).max(0.0)))
                / ((age_ma + d_t) - (age_ma - d_t).max(0.0));
            let age_1s = (sigma_b * SK_U238_U235) / dr.abs().max(1e-12);
            out.push(("age_ma", age_ma.into()));
            out.push(("age_1sigma_ma", age_1s.into()));
            out.push(("age_2sigma_ma", (2.0 * age_1s).into()));
        }
    }

    Ok(receipt(ISOCHRON_FORMAT, request, Value::object(out)))
}

fn isochron_svg(
    pts: &[YorkPoint],
    details: &crate::geochronology::YorkDetails,
    x_span: (f64, f64),
    x_lbl: &str,
    y_lbl: &str,
    mswd: f64,
) -> String {
    let line = &details.line;
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let (xmin, xmax) = x_span;
    let (ymin, ymax) = padded_range(
        pts.iter()
            .flat_map(|p| [p.y - 2.0 * p.sigma_y, p.y + 2.0 * p.sigma_y])
            .chain([
                line.intercept + line.slope * xmin,
                line.intercept + line.slope * xmax,
            ]),
        (0.0, 1.0),
    );
    let sx = |x: f64| pad_l + (x - xmin) / (xmax - xmin) * pw;
    let sy = |y: f64| pad_t + ph - (y - ymin) / (ymax - ymin) * ph;

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">York (2004) Isochron Fit (MSWD = {mswd:.3})</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );

    // 95% confidence envelope polygon
    let mut upper = String::new();
    let mut lower = Vec::new();
    for i in 0..=24 {
        let fx = xmin + (xmax - xmin) * (i as f64 / 24.0);
        let fy = line.intercept + line.slope * fx;
        let sd =
            (line.variance_intercept + fx * fx * line.variance_slope + 2.0 * fx * line.covariance)
                .max(0.0)
                .sqrt();
        let cmd = if i == 0 { "M" } else { "L" };
        let _ = write!(upper, " {cmd} {:.2} {:.2}", sx(fx), sy(fy + 1.96 * sd));
        lower.push((sx(fx), sy(fy - 1.96 * sd)));
    }
    for (lx, ly) in lower.into_iter().rev() {
        let _ = write!(upper, " L {lx:.2} {ly:.2}");
    }
    let _ = write!(
        out,
        "<path d=\"{} Z\" fill=\"#b34926\" opacity=\"0.14\"/>\
         <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#b34926\" stroke-width=\"2.0\"/>",
        upper.trim(),
        sx(xmin),
        sy(line.intercept + line.slope * xmin),
        sx(xmax),
        sy(line.intercept + line.slope * xmax),
    );

    // 2-sigma crosshairs / ellipses
    for p in pts {
        let px = sx(p.x);
        let py = sy(p.y);
        let dx = 2.0 * p.sigma_x / (xmax - xmin) * pw;
        let dy = 2.0 * p.sigma_y / (ymax - ymin) * ph;
        let _ = write!(
            out,
            "<ellipse cx=\"{px:.2}\" cy=\"{py:.2}\" rx=\"{:.2}\" ry=\"{:.2}\" fill=\"#0d5c75\" fill-opacity=\"0.22\" stroke=\"#0d5c75\" stroke-width=\"1.1\"/>\
             <circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"2.6\" fill=\"#0d5c75\"/>",
            dx.max(1.5),
            dy.max(1.5)
        );
    }

    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">{}</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">{}</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        xml_escape(x_lbl),
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
        xml_escape(y_lbl),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn york_matches_york2004_table1_pearson_and_correlated_synthetic_isochron() {
        // York et al. (2004) Am. J. Phys. 72(3) Table I Pearson benchmark
        let x: [f64; 10] = [0., 0.9, 1.8, 2.6, 3.3, 4.4, 5.2, 6.1, 6.5, 7.4];
        let y: [f64; 10] = [5.9, 5.4, 4.4, 4.6, 3.5, 3.7, 2.8, 2.8, 2.4, 1.5];
        let wx: [f64; 10] = [1000., 1000., 500., 800., 200., 80., 60., 20., 1.8, 1.];
        let wy: [f64; 10] = [1., 1.8, 4., 8., 20., 20., 70., 70., 100., 500.];
        let pts_json: Vec<Value> = (0..10)
            .map(|i| {
                Value::object([
                    ("id", format!("Pt{}", i + 1).into()),
                    ("x", x[i].into()),
                    ("y", y[i].into()),
                    ("x_sigma", (1.0 / wx[i].sqrt()).into()),
                    ("y_sigma", (1.0 / wy[i].sqrt()).into()),
                    ("rho", 0.0.into()),
                ])
            })
            .collect();
        let req = Value::object([
            ("source", "York 2004 Table I".into()),
            ("points", Value::Array(pts_json)),
        ]);
        let res = run_york_isochron(&req).unwrap();
        let r = res.get("result").unwrap();
        assert!((r.get("slope").unwrap().number().unwrap() + 0.480533407).abs() < 1e-6);
        assert!((r.get("intercept").unwrap().number().unwrap() - 5.479910225).abs() < 1e-6);
        assert!((r.get("slope_1sigma").unwrap().number().unwrap() - 0.057985009).abs() < 1e-6);
        assert!((r.get("intercept_1sigma").unwrap().number().unwrap() - 0.294970735).abs() < 1e-6);
        assert!((r.get("chi2").unwrap().number().unwrap() - 11.866353).abs() < 1e-5);
        assert!((r.get("mswd").unwrap().number().unwrap() - 1.483294).abs() < 1e-5);

        // Synthetic correlated Rb-Sr isochron with rho != 0 and known exact age 450 Ma, initial = 0.705
        let age_ma = 450.0;
        let slope_true = exp_m1(LAMBDA_RB87_VILLA_PER_MA * age_ma);
        let init_true = 0.705;
        let rb_sr: [f64; 4] = [0.2, 1.1, 2.5, 4.0];
        let iso_pts: Vec<Value> = rb_sr
            .iter()
            .enumerate()
            .map(|(i, &xv)| {
                Value::object([
                    ("id", format!("S{}", i + 1).into()),
                    ("x", xv.into()),
                    ("y", (init_true + slope_true * xv).into()),
                    ("x_sigma", (0.01 * xv.max(0.1)).into()),
                    ("y_sigma", 0.0001.into()),
                    ("rho", 0.65.into()),
                ])
            })
            .collect();
        let iso_res = run_york_isochron(&Value::object([
            ("source", "synthetic Rb-Sr".into()),
            ("system", "rb-sr".into()),
            ("points", Value::Array(iso_pts)),
        ]))
        .unwrap();
        let ir = iso_res.get("result").unwrap();
        assert!((ir.get("age_ma").unwrap().number().unwrap() - age_ma).abs() < 1e-9);
        assert!((ir.get("initial_ratio").unwrap().number().unwrap() - init_true).abs() < 1e-12);
    }

    #[test]
    fn chur_dm_stacey_kramers_and_depaolo_afc_match_references() {
        let (p64_0, p74_0, p84_0, _) = stacey_kramers_at(0.0);
        assert!((p64_0 - 18.700).abs() < 1e-2);
        assert!((p74_0 - 15.628).abs() < 1e-2);
        assert!((p84_0 - 38.63).abs() < 1e-2);
        let (inv_t, inv_mu, _) = invert_sk_stage2(p64_0, p74_0, Some(p84_0)).unwrap();
        assert!(inv_t.abs() < 1e-4);
        assert!((inv_mu - SK_STAGE2_MU2).abs() < 1e-4);

        let chur_nd_at_1200 = chur_at(1200.0, CHUR_BOUVIER_ND143_144, CHUR_BOUVIER_SM147_144);
        let dm_nd_at_1200 =
            DM_GOLDSTEIN_ND143_144 - DM_GOLDSTEIN_SM147_144 * exp_m1(LAMBDA_SM147_PER_MA * 1200.0);
        let sample_dm_now = dm_nd_at_1200 + 0.12 * exp_m1(LAMBDA_SM147_PER_MA * 1200.0);

        let req = Value::object([
            ("source", "radiogenic test".into()),
            (
                "samples",
                Value::Array(vec![
                    Value::object([
                        ("id", "CHUR".into()),
                        ("age_ma", 1200.0.into()),
                        ("sr87_sr86", 0.706.into()),
                        ("rb87_sr86", 0.1.into()),
                        (
                            "nd143_nd144",
                            (chur_nd_at_1200 + 0.15 * exp_m1(LAMBDA_SM147_PER_MA * 1200.0)).into(),
                        ),
                        ("sm147_nd144", 0.15.into()),
                    ]),
                    Value::object([
                        ("id", "JUV_DM".into()),
                        ("age_ma", 1200.0.into()),
                        ("nd143_nd144", sample_dm_now.into()),
                        ("sm147_nd144", 0.12.into()),
                    ]),
                ]),
            ),
            (
                "pb_samples",
                Value::Array(vec![Value::object([
                    ("id", "SK1500".into()),
                    ("pb206_pb204", stacey_kramers_at(1500.0).0.into()),
                    ("pb207_pb204", stacey_kramers_at(1500.0).1.into()),
                    ("pb208_pb204", stacey_kramers_at(1500.0).2.into()),
                ])]),
            ),
            (
                "afc",
                Value::object([
                    ("assimilation_to_crystallization_ratio", 0.35.into()),
                    (
                        "melt_fractions",
                        Value::Array(vec![1.0.into(), 0.7.into(), 0.4.into()]),
                    ),
                    (
                        "sr",
                        Value::object([
                            ("initial_ppm", 300.0.into()),
                            ("assimilant_ppm", 200.0.into()),
                            ("d", 1.2.into()),
                            ("initial_ratio", 0.7035.into()),
                            ("assimilant_ratio", 0.7200.into()),
                        ]),
                    ),
                    (
                        "nd",
                        Value::object([
                            ("initial_ppm", 15.0.into()),
                            ("assimilant_ppm", 30.0.into()),
                            ("d", 0.25.into()),
                            ("initial_epsilon", 8.0.into()),
                            ("assimilant_epsilon", (-12.0_f64).into()),
                        ]),
                    ),
                ]),
            ),
        ]);
        let res = analyze_radiogenic(&req).unwrap();
        let r = res.get("result").unwrap();
        let Value::Array(samps) = r.get("samples").unwrap() else {
            panic!("expected samples");
        };
        assert!(
            samps[0]
                .get("epsilon_nd_t")
                .unwrap()
                .number()
                .unwrap()
                .abs()
                < 1e-10
        );
        assert!((samps[1].get("t_dm_ma").unwrap().number().unwrap() - 1200.0).abs() < 1e-8);
        let Value::Array(pbs) = r.get("pb_samples").unwrap() else {
            panic!("expected pb_samples");
        };
        assert!((pbs[0].get("sk_model_age_ma").unwrap().number().unwrap() - 1500.0).abs() < 1e-4);
        let Value::Array(pts) = r.get("afc").unwrap().get("points").unwrap() else {
            panic!("expected afc points");
        };
        for row in pts {
            assert!(
                row.get("closure_residual_sr")
                    .unwrap()
                    .number()
                    .unwrap()
                    .abs()
                    < 1e-10
            );
            assert!(
                row.get("closure_residual_nd")
                    .unwrap()
                    .number()
                    .unwrap()
                    .abs()
                    < 1e-10
            );
        }
    }
}
