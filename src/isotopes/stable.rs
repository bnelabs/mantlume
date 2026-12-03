//! Stable isotope scale conversions, fractionation factors, Rayleigh/closed distillation,
//! Taylor (1977) water-rock exchange, and clumped-isotope (Delta47) paleothermometry.

use super::{STABLE_FORMAT, bisect, padded_range, xml_escape};
use crate::experiment::{fields, label, list};
use crate::json::Value;
use crate::numerics::{exp, ln};
use crate::research::{bounded, receipt};
use std::fmt::Write as _;

const VPDB_TO_VSMOW_SLOPE: f64 = 1.03091;
const VPDB_TO_VSMOW_OFFSET: f64 = 30.91;

#[derive(Clone, Copy)]
enum CalibLaw {
    /// 1000 * ln(alpha) = a * 1e6 / T_K^2 + b * 1e3 / T_K + c
    ReciprocalTemp { a: f64, b: f64, c: f64 },
    /// 1000 * ln(alpha) = a + b * T_C (e.g. Romanek et al. 1992)
    LinearCelsius { a: f64, b: f64 },
}

#[derive(Clone, Copy)]
struct FractionationSpec {
    id: &'static str,
    element: &'static str,
    phases: &'static str,
    citation: &'static str,
    t_min_c: f64,
    t_max_c: f64,
    law: CalibLaw,
}

impl FractionationSpec {
    fn thousand_ln_alpha(self, temp_c: f64) -> f64 {
        let t_k = temp_c + 273.15;
        match self.law {
            CalibLaw::ReciprocalTemp { a, b, c } => {
                let inv_t = 1000.0 / t_k;
                a * inv_t * inv_t + b * inv_t + c
            }
            CalibLaw::LinearCelsius { a, b } => a + b * temp_c,
        }
    }

    fn invert_temp_c(self, obs_1000_ln_alpha: f64) -> Result<(f64, bool), String> {
        let f_min = self.thousand_ln_alpha(self.t_min_c);
        let f_max = self.thousand_ln_alpha(self.t_max_c);
        let (lo_v, hi_v) = if f_min <= f_max {
            (f_min, f_max)
        } else {
            (f_max, f_min)
        };
        let in_domain = (lo_v - 1e-9..=hi_v + 1e-9).contains(&obs_1000_ln_alpha);
        let temp_c = match self.law {
            CalibLaw::LinearCelsius { a, b } => (obs_1000_ln_alpha - a) / b,
            CalibLaw::ReciprocalTemp { a, b, c } => {
                if a.abs() > 1e-12 && b.abs() <= 1e-12 {
                    let rhs = (obs_1000_ln_alpha - c) / a;
                    if rhs <= 0.0 {
                        return Err(format!(
                            "Observed 1000*ln(alpha)={obs_1000_ln_alpha:.4} has no real temperature for {}.",
                            self.id
                        ));
                    }
                    1000.0 / rhs.sqrt() - 273.15
                } else {
                    if !in_domain {
                        // Extend monotonic search gently within wide physical T bounds [ -50, 1400 ]
                        let lo = -50.0_f64.min(self.t_min_c);
                        let hi = 1400.0_f64.max(self.t_max_c);
                        let fl = self.thousand_ln_alpha(lo) - obs_1000_ln_alpha;
                        let fh = self.thousand_ln_alpha(hi) - obs_1000_ln_alpha;
                        if (fl > 0.0) == (fh > 0.0) {
                            return Err(format!(
                                "Observed fractionation {obs_1000_ln_alpha:.3} permil is outside invertible range of {}.",
                                self.id
                            ));
                        }
                        bisect(lo, hi, |t| self.thousand_ln_alpha(t) - obs_1000_ln_alpha)
                    } else {
                        bisect(self.t_min_c, self.t_max_c, |t| {
                            self.thousand_ln_alpha(t) - obs_1000_ln_alpha
                        })
                    }
                }
            }
        };
        Ok((temp_c, in_domain))
    }
}

const FRACTIONATIONS: &[FractionationSpec] = &[
    FractionationSpec {
        id: "calcite-water-o",
        element: "O",
        phases: "calcite - liquid water",
        citation: "Kim & O'Neil (1997), Geochim. Cosmochim. Acta 61, 3461-3475",
        t_min_c: 0.0,
        t_max_c: 40.0,
        law: CalibLaw::ReciprocalTemp {
            a: 0.0,
            b: 18.03,
            c: -32.42,
        },
    },
    FractionationSpec {
        id: "calcite-water-o-oneil1969",
        element: "O",
        phases: "calcite - liquid water",
        citation: "O'Neil et al. (1969), J. Chem. Phys. 51, 5547-5558",
        t_min_c: 0.0,
        t_max_c: 500.0,
        law: CalibLaw::ReciprocalTemp {
            a: 2.78,
            b: 0.0,
            c: -2.89,
        },
    },
    FractionationSpec {
        id: "quartz-water-o",
        element: "O",
        phases: "quartz - water",
        citation: "Matsuhisa et al. (1979), Geochim. Cosmochim. Acta 43, 1131-1140",
        t_min_c: 250.0,
        t_max_c: 500.0,
        law: CalibLaw::ReciprocalTemp {
            a: 3.34,
            b: 0.0,
            c: -3.31,
        },
    },
    FractionationSpec {
        id: "quartz-water-o-clayton1972",
        element: "O",
        phases: "quartz - water",
        citation: "Clayton et al. (1972), J. Geophys. Res. 77, 3057-3067",
        t_min_c: 200.0,
        t_max_c: 500.0,
        law: CalibLaw::ReciprocalTemp {
            a: 3.38,
            b: 0.0,
            c: -3.40,
        },
    },
    FractionationSpec {
        id: "quartz-calcite-o",
        element: "O",
        phases: "quartz - calcite",
        citation: "Sharp & Kirschner (1994), Contrib. Mineral. Petrol. 117, 159-168",
        t_min_c: 200.0,
        t_max_c: 800.0,
        law: CalibLaw::ReciprocalTemp {
            a: 0.87,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "quartz-magnetite-o",
        element: "O",
        phases: "quartz - magnetite",
        citation: "Chiba et al. (1989), Geochim. Cosmochim. Acta 53, 2985-2995",
        t_min_c: 400.0,
        t_max_c: 1000.0,
        law: CalibLaw::ReciprocalTemp {
            a: 6.29,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "quartz-albite-o",
        element: "O",
        phases: "quartz - albite",
        citation: "Chiba et al. (1989), Geochim. Cosmochim. Acta 53, 2985-2995",
        t_min_c: 400.0,
        t_max_c: 1000.0,
        law: CalibLaw::ReciprocalTemp {
            a: 0.94,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "quartz-muscovite-o",
        element: "O",
        phases: "quartz - muscovite",
        citation: "Chacko et al. (1996), Geochim. Cosmochim. Acta 60, 2595-2608",
        t_min_c: 300.0,
        t_max_c: 800.0,
        law: CalibLaw::ReciprocalTemp {
            a: 2.38,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "albite-water-o",
        element: "O",
        phases: "albite - water",
        citation: "Matsuhisa et al. (1979), Geochim. Cosmochim. Acta 43, 1131-1140",
        t_min_c: 400.0,
        t_max_c: 500.0,
        law: CalibLaw::ReciprocalTemp {
            a: 2.39,
            b: 0.0,
            c: -2.51,
        },
    },
    FractionationSpec {
        id: "calcite-co2-c",
        element: "C",
        phases: "calcite - CO2(g)",
        citation: "Romanek et al. (1992), Geochim. Cosmochim. Acta 56, 419-430",
        t_min_c: 10.0,
        t_max_c: 40.0,
        law: CalibLaw::LinearCelsius { a: 11.98, b: -0.12 },
    },
    FractionationSpec {
        id: "pyrite-sphalerite-s",
        element: "S",
        phases: "pyrite - sphalerite",
        citation: "Kajiwara & Krouse (1971), Can. J. Earth Sci. 8, 1397-1408",
        t_min_c: 150.0,
        t_max_c: 600.0,
        law: CalibLaw::ReciprocalTemp {
            a: 0.30,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "sphalerite-galena-s",
        element: "S",
        phases: "sphalerite - galena",
        citation: "Kajiwara & Krouse (1971), Can. J. Earth Sci. 8, 1397-1408",
        t_min_c: 110.0,
        t_max_c: 600.0,
        law: CalibLaw::ReciprocalTemp {
            a: 0.73,
            b: 0.0,
            c: 0.0,
        },
    },
    FractionationSpec {
        id: "water-vapor-o",
        element: "O",
        phases: "liquid water - water vapor",
        citation: "Majoube (1971), J. Chim. Phys. 68, 1423-1436",
        t_min_c: 0.0,
        t_max_c: 100.0,
        law: CalibLaw::ReciprocalTemp {
            a: 1.137,
            b: -0.4156,
            c: -2.0667,
        },
    },
    FractionationSpec {
        id: "water-vapor-h",
        element: "H",
        phases: "liquid water - water vapor",
        citation: "Majoube (1971), J. Chim. Phys. 68, 1423-1436",
        t_min_c: 0.0,
        t_max_c: 100.0,
        law: CalibLaw::ReciprocalTemp {
            a: 24.844,
            b: -76.248,
            c: 52.612,
        },
    },
];

fn lookup_pair(id: &str) -> Result<FractionationSpec, String> {
    FRACTIONATIONS
        .iter()
        .copied()
        .find(|spec| spec.id == id)
        .ok_or_else(|| {
            format!(
                "Unknown stable isotope fractionation pair '{id}'. Supported pairs include calcite-water-o, calcite-water-o-oneil1969, quartz-water-o, quartz-calcite-o, quartz-magnetite-o, quartz-muscovite-o, calcite-co2-c, pyrite-sphalerite-s, sphalerite-galena-s, water-vapor-o, water-vapor-h."
            )
        })
}

fn eval_pair_at_temp(spec: FractionationSpec, temp_c: f64) -> Result<(f64, f64), String> {
    if temp_c < spec.t_min_c || temp_c > spec.t_max_c {
        return Err(format!(
            "Temperature {temp_c} C is outside the valid domain [{}, {}] C for {} ({}).",
            spec.t_min_c, spec.t_max_c, spec.id, spec.citation
        ));
    }
    let k1000 = spec.thousand_ln_alpha(temp_c);
    let alpha = exp(k1000 / 1000.0);
    Ok((k1000, alpha))
}

#[derive(Clone, Copy)]
struct ClumpedCalib {
    id: &'static str,
    citation: &'static str,
    slope: f64,
    intercept: f64,
    t_min_c: f64,
    t_max_c: f64,
}

const CLUMPED_CALIBS: &[ClumpedCalib] = &[
    ClumpedCalib {
        id: "anderson-2021",
        citation: "Anderson et al. (2021), Geophys. Res. Lett. 48, e2020GL092069 (I-CDES)",
        slope: 0.0391,
        intercept: 0.154,
        t_min_c: 0.5,
        t_max_c: 1100.0,
    },
    ClumpedCalib {
        id: "petersen-2019",
        citation: "Petersen et al. (2019), Geochem. Geophys. Geosyst. 20, 3495-3519",
        slope: 0.0383,
        intercept: 0.258,
        t_min_c: 0.0,
        t_max_c: 1100.0,
    },
    ClumpedCalib {
        id: "kelson-2017",
        citation: "Kelson et al. (2017), Geochim. Cosmochim. Acta 197, 104-131",
        slope: 0.0417,
        intercept: 0.139,
        t_min_c: 0.0,
        t_max_c: 90.0,
    },
];

fn lookup_clumped(id: &str) -> Result<ClumpedCalib, String> {
    CLUMPED_CALIBS
        .iter()
        .copied()
        .find(|c| c.id == id)
        .ok_or_else(|| {
            format!("Unknown Delta47 calibration '{id}'. Choose anderson-2021, petersen-2019, or kelson-2017.")
        })
}

fn process_conversions(rows: &[Value]) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        fields(
            row,
            "stable isotope conversion",
            &[
                "id",
                "system",
                "scale",
                "delta18o_vpdb",
                "delta18o_vsmow",
                "deltad_vsmow",
                "delta_a_permil",
                "delta_b_permil",
            ],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Sample {}", idx + 1));

        let mut pairs: Vec<(&'static str, Value)> = Vec::new();
        pairs.push(("id", id.into()));
        let mut o_vsmow = None;
        if let Some(v) = row.get("delta18o_vpdb").and_then(Value::number) {
            if !(-200.0..=500.0).contains(&v) {
                return Err("delta18o_vpdb must lie in [-200, 500] permil.".into());
            }
            let converted = VPDB_TO_VSMOW_SLOPE * v + VPDB_TO_VSMOW_OFFSET;
            o_vsmow = Some(converted);
            pairs.push(("delta18o_vpdb_input", v.into()));
            pairs.push(("delta18o_vsmow_converted", converted.into()));
        }
        if let Some(v) = row.get("delta18o_vsmow").and_then(Value::number) {
            if !(-200.0..=500.0).contains(&v) {
                return Err("delta18o_vsmow must lie in [-200, 500] permil.".into());
            }
            let converted = (v - VPDB_TO_VSMOW_OFFSET) / VPDB_TO_VSMOW_SLOPE;
            o_vsmow = Some(v);
            pairs.push(("delta18o_vsmow_input", v.into()));
            pairs.push(("delta18o_vpdb_converted", converted.into()));
        }
        if let Some(d_d) = row.get("deltad_vsmow").and_then(Value::number) {
            if !(-900.0..=1000.0).contains(&d_d) {
                return Err("deltad_vsmow must lie in [-900, 1000] permil.".into());
            }
            pairs.push(("deltad_vsmow_input", d_d.into()));
            if let Some(d18) = o_vsmow {
                let d_excess = d_d - 8.0 * d18;
                let gmwl_pred = 8.0 * d18 + 10.0;
                pairs.push(("gmwl_deuterium_excess_permil", d_excess.into()));
                pairs.push(("gmwl_predicted_deltad_permil", gmwl_pred.into()));
            }
        }
        if let (Some(da), Some(db)) = (
            row.get("delta_a_permil").and_then(Value::number),
            row.get("delta_b_permil").and_then(Value::number),
        ) {
            let denom = 1000.0 + db;
            let numer = 1000.0 + da;
            if denom <= 0.0 || numer <= 0.0 {
                return Err("Delta values must exceed -1000 permil.".into());
            }
            let alpha = numer / denom;
            let thousand_ln_alpha = 1000.0 * ln(alpha);
            pairs.push(("big_delta_ab_permil", (da - db).into()));
            pairs.push(("alpha_ab", alpha.into()));
            pairs.push(("thousand_ln_alpha_ab", thousand_ln_alpha.into()));
        }
        if let Some(scale) = row.get("scale").and_then(Value::text) {
            pairs.push(("scale", scale.into()));
        }
        if let Some(system) = row.get("system").and_then(Value::text) {
            pairs.push(("system", system.into()));
        }
        pairs.push((
            "scale_citation",
            "Coplen et al. (1983), Nature 302, 236-238; Brand et al. (2014)".into(),
        ));
        out.push(Value::object(pairs));
    }
    Ok(out)
}

fn process_fractionations(rows: &[Value]) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        fields(row, "fractionation lookup", &["pair", "temperature_c"])?;
        let pair_id = label(row, "pair")?;
        let spec = lookup_pair(pair_id)?;
        let temp_c = bounded(row, "temperature_c", -50.0, 1500.0)?;
        let (k1000, alpha) = eval_pair_at_temp(spec, temp_c)?;
        out.push(Value::object([
            ("pair", spec.id.into()),
            ("element", spec.element.into()),
            ("phases", spec.phases.into()),
            ("temperature_c", temp_c.into()),
            ("thousand_ln_alpha", k1000.into()),
            ("alpha", alpha.into()),
            ("citation", spec.citation.into()),
            (
                "valid_temperature_c",
                Value::Array(vec![spec.t_min_c.into(), spec.t_max_c.into()]),
            ),
        ]));
    }
    Ok(out)
}

fn process_thermometry(rows: &[Value]) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        fields(
            row,
            "stable isotope thermometer",
            &[
                "id",
                "pair",
                "delta_a_permil",
                "delta_b_permil",
                "delta_ab_permil",
            ],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Pair {}", idx + 1));
        let pair_id = label(row, "pair")?;
        let spec = lookup_pair(pair_id)?;
        let (obs_k1000, big_delta) =
            if let Some(dab) = row.get("delta_ab_permil").and_then(Value::number) {
                (dab, dab)
            } else {
                let da = bounded(row, "delta_a_permil", -999.0, 1000.0)?;
                let db = bounded(row, "delta_b_permil", -999.0, 1000.0)?;
                let alpha = (1000.0 + da) / (1000.0 + db);
                (1000.0 * ln(alpha), da - db)
            };
        let (temp_c, in_domain) = spec.invert_temp_c(obs_k1000)?;
        out.push(Value::object([
            ("id", id.into()),
            ("pair", spec.id.into()),
            ("phases", spec.phases.into()),
            ("big_delta_permil", big_delta.into()),
            ("thousand_ln_alpha", obs_k1000.into()),
            ("temperature_c", temp_c.into()),
            ("in_calibration_domain", Value::Bool(in_domain)),
            (
                "valid_temperature_c",
                Value::Array(vec![spec.t_min_c.into(), spec.t_max_c.into()]),
            ),
            ("citation", spec.citation.into()),
        ]));
    }
    Ok(out)
}

type RayleighCurvePoint = (f64, f64, f64, f64);
type WaterRockCurvePoint = (f64, f64, f64);

struct WrPlot<'a> {
    points: &'a [WaterRockCurvePoint],
    dual_hd: bool,
}

fn process_rayleigh(obj: &Value) -> Result<(Value, Vec<RayleighCurvePoint>), String> {
    fields(
        obj,
        "Rayleigh distillation",
        &[
            "initial_delta_permil",
            "alpha",
            "pair",
            "temperature_c",
            "fractions",
        ],
    )?;
    let d0 = bounded(obj, "initial_delta_permil", -950.0, 1000.0)?;
    let (alpha, resolved_from) = if obj.get("alpha").is_some() {
        (
            bounded(obj, "alpha", 0.5, 1.5)?,
            "explicit_alpha".to_owned(),
        )
    } else {
        let pair_id = label(obj, "pair")?;
        let spec = lookup_pair(pair_id)?;
        let temp_c = bounded(obj, "temperature_c", -50.0, 1500.0)?;
        let (_, a) = eval_pair_at_temp(spec, temp_c)?;
        // Pair fractionation is typically phase_A / phase_B (reactant/residual -> product fractionated out: alpha_product_reactant = 1/alpha)
        (a, format!("{} @ {} C", spec.id, temp_c))
    };

    let fractions: Vec<f64> = if let Some(arr) = obj.get("fractions") {
        list(arr, "residual fractions", 1, 200)?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|f| *f > 0.0 && *f <= 1.0)
                    .ok_or_else(|| "Residual fractions must satisfy 0 < f <= 1.".to_owned())
            })
            .collect::<Result<_, _>>()?
    } else {
        (0..=20)
            .map(|i| 1.0 - 0.95 * (f64::from(i) / 20.0))
            .collect()
    };

    let mut rows = Vec::with_capacity(fractions.len());
    let mut curve = Vec::with_capacity(fractions.len());
    for f in fractions {
        // Rayleigh open-system: R_res / R_0 = f^(alpha - 1)
        let f_pow = exp((alpha - 1.0) * ln(f));
        let d_rayleigh = (d0 + 1000.0) * f_pow - 1000.0;
        let d_inst = alpha * (d_rayleigh + 1000.0) - 1000.0;
        let d_cum = if (1.0 - f).abs() <= 1e-12 {
            d_inst
        } else {
            ((d0 + 1000.0) * (1.0 - f * f_pow) / (1.0 - f)) - 1000.0
        };
        let rayleigh_balance = if (1.0 - f).abs() <= 1e-12 {
            d_rayleigh - d0
        } else {
            f * d_rayleigh + (1.0 - f) * d_cum - d0
        };

        // Closed-system equilibrium:
        // R0 = R_res * [ f + alpha*(1 - f) ] -> delta exact without small-delta approx
        let denom = f + alpha * (1.0 - f);
        let d_closed_res = (d0 + 1000.0) / denom - 1000.0;
        let d_closed_prod = alpha * (d_closed_res + 1000.0) - 1000.0;
        let closed_balance = f * d_closed_res + (1.0 - f) * d_closed_prod - d0;

        curve.push((f, d_rayleigh, d_cum, d_closed_res));
        rows.push(Value::object([
            ("f_remaining", f.into()),
            ("residual_delta_permil", d_rayleigh.into()),
            ("instantaneous_product_delta_permil", d_inst.into()),
            ("cumulative_product_delta_permil", d_cum.into()),
            ("rayleigh_mass_balance_residual", rayleigh_balance.into()),
            ("closed_residual_delta_permil", d_closed_res.into()),
            ("closed_product_delta_permil", d_closed_prod.into()),
            ("closed_mass_balance_residual", closed_balance.into()),
        ]));
    }

    Ok((
        Value::object([
            ("initial_delta_permil", d0.into()),
            ("alpha", alpha.into()),
            ("alpha_source", resolved_from.into()),
            ("points", Value::Array(rows)),
        ]),
        curve,
    ))
}

fn process_water_rock(obj: &Value) -> Result<(Value, Vec<WaterRockCurvePoint>), String> {
    fields(
        obj,
        "Taylor water-rock exchange",
        &[
            "initial_rock_delta_permil",
            "initial_water_delta_permil",
            "delta_rock_water_permil",
            "pair",
            "temperature_c",
            "wr_ratios",
            "final_rock_delta_permil",
            "initial_rock_deltad_permil",
            "initial_water_deltad_permil",
            "delta_rock_water_h_permil",
        ],
    )?;
    let d_ri = bounded(obj, "initial_rock_delta_permil", -900.0, 1000.0)?;
    let d_wi = bounded(obj, "initial_water_delta_permil", -900.0, 1000.0)?;
    let delta_rw = if obj.get("delta_rock_water_permil").is_some() {
        bounded(obj, "delta_rock_water_permil", -200.0, 200.0)?
    } else {
        let pair_id = label(obj, "pair")?;
        let spec = lookup_pair(pair_id)?;
        let temp_c = bounded(obj, "temperature_c", -50.0, 1500.0)?;
        eval_pair_at_temp(spec, temp_c)?.0
    };
    let d_eq = d_wi + delta_rw;

    let h_pair = match (
        obj.get("initial_rock_deltad_permil")
            .and_then(Value::number),
        obj.get("initial_water_deltad_permil")
            .and_then(Value::number),
    ) {
        (Some(hr), Some(hw)) => {
            let dh = obj
                .get("delta_rock_water_h_permil")
                .map(|_| bounded(obj, "delta_rock_water_h_permil", -300.0, 300.0))
                .transpose()?
                .unwrap_or(-35.0);
            Some((hr, hw, hw + dh))
        }
        _ => None,
    };

    let wr_ratios: Vec<f64> = if let Some(arr) = obj.get("wr_ratios") {
        list(arr, "water-rock ratios", 1, 200)?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|w| *w >= 0.0 && *w <= 1e5)
                    .ok_or_else(|| "Water-rock ratios must be in [0, 1e5].".to_owned())
            })
            .collect::<Result<_, _>>()?
    } else {
        vec![
            0.0, 0.02, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 15.0, 30.0, 60.0,
        ]
    };

    let mut rows = Vec::with_capacity(wr_ratios.len());
    let mut curve = Vec::with_capacity(wr_ratios.len());
    for wr in wr_ratios {
        let d_rf_closed = (d_ri + wr * d_eq) / (1.0 + wr);
        let d_wf_closed = d_rf_closed - delta_rw;
        let d_rf_open = d_eq + (d_ri - d_eq) * exp(-wr);
        let d_wf_open = d_rf_open - delta_rw;

        let mut item = vec![
            ("wr_ratio", wr.into()),
            ("closed_rock_delta_permil", d_rf_closed.into()),
            ("closed_water_delta_permil", d_wf_closed.into()),
            ("open_rock_delta_permil", d_rf_open.into()),
            ("open_water_delta_permil", d_wf_open.into()),
        ];
        if let Some((hr, _, heq)) = h_pair {
            let h_closed = (hr + wr * heq) / (1.0 + wr);
            let h_open = heq + (hr - heq) * exp(-wr);
            item.push(("closed_rock_deltad_permil", h_closed.into()));
            item.push(("open_rock_deltad_permil", h_open.into()));
            curve.push((d_rf_closed, h_closed, wr));
        } else {
            curve.push((wr, d_rf_closed, d_rf_open));
        }
        rows.push(Value::object(item));
    }

    let inverted = if let Some(d_rf) = obj.get("final_rock_delta_permil").and_then(Value::number) {
        let span_target = d_eq - d_rf;
        let span_total = d_eq - d_ri;
        if span_total.abs() <= 1e-12 || span_target.signum() != span_total.signum() {
            Value::object([
                ("status", "outside_mixing_segment".into()),
                ("closed_wr", Value::Null),
                ("open_wr", Value::Null),
            ])
        } else {
            let closed_wr = (d_rf - d_ri) / (d_eq - d_rf);
            let open_wr = ln(1.0 + closed_wr);
            Value::object([
                ("status", "inverted".into()),
                ("final_rock_delta_permil", d_rf.into()),
                ("closed_wr", closed_wr.into()),
                ("open_wr", open_wr.into()),
            ])
        }
    } else {
        Value::Null
    };

    Ok((
        Value::object([
            ("initial_rock_delta_permil", d_ri.into()),
            ("initial_water_delta_permil", d_wi.into()),
            ("delta_rock_water_permil", delta_rw.into()),
            ("equilibrated_rock_delta_permil", d_eq.into()),
            ("inverted_wr", inverted),
            ("dual_isotope_hd_enabled", Value::Bool(h_pair.is_some())),
            (
                "citation",
                "Taylor (1977), J. Geol. Soc. London 133, 509-558".into(),
            ),
            ("points", Value::Array(rows)),
        ]),
        curve,
    ))
}

fn process_clumped(rows: &[Value]) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        fields(
            row,
            "clumped isotope sample",
            &[
                "id",
                "delta47_permil",
                "delta47_1sigma",
                "calibration",
                "carbonate_delta18o_vpdb",
            ],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Clumped {}", idx + 1));
        let cal_id = row
            .get("calibration")
            .and_then(Value::text)
            .unwrap_or("anderson-2021");
        let cal = lookup_clumped(cal_id)?;
        let d47 = bounded(row, "delta47_permil", cal.intercept + 1e-6, 1.2)?;
        let t_k = (cal.slope * 1e6 / (d47 - cal.intercept)).sqrt();
        let temp_c = t_k - 273.15;
        let in_domain = (cal.t_min_c..=cal.t_max_c).contains(&temp_c);
        // |dT/d(Delta47)| = 0.5 * T_K^3 / (slope * 1e6)
        let d_t_d_d47 = 0.5 * t_k.powi(3) / (cal.slope * 1e6);
        let temp_1sigma = row
            .get("delta47_1sigma")
            .map(|_| bounded(row, "delta47_1sigma", 0.0, 0.5))
            .transpose()?
            .map(|s| s * d_t_d_d47);

        let (water_o_vsmow, water_law) =
            if let Some(d18_vpdb) = row.get("carbonate_delta18o_vpdb").and_then(Value::number) {
                let d18_vsmow = VPDB_TO_VSMOW_SLOPE * d18_vpdb + VPDB_TO_VSMOW_OFFSET;
                let (spec, law_label) = if temp_c <= 40.0 {
                    (
                        lookup_pair("calcite-water-o")?,
                        "calcite-water-o (Kim & O'Neil 1997)",
                    )
                } else {
                    (
                        lookup_pair("calcite-water-o-oneil1969")?,
                        "calcite-water-o-oneil1969 (O'Neil et al. 1969)",
                    )
                };
                let k1000 = spec.thousand_ln_alpha(temp_c.max(spec.t_min_c).min(spec.t_max_c));
                let alpha = exp(k1000 / 1000.0);
                let rw = (1000.0 + d18_vsmow) / alpha - 1000.0;
                (Some(rw), Some(law_label))
            } else {
                (None, None)
            };

        out.push(Value::object([
            ("id", id.into()),
            ("calibration", cal.id.into()),
            ("delta47_permil", d47.into()),
            ("temperature_c", temp_c.into()),
            (
                "temperature_1sigma_c",
                temp_1sigma.map_or(Value::Null, Value::from),
            ),
            ("in_calibration_domain", Value::Bool(in_domain)),
            (
                "water_delta18o_vsmow",
                water_o_vsmow.map_or(Value::Null, Value::from),
            ),
            (
                "water_fractionation_law",
                water_law.map_or(Value::Null, Value::from),
            ),
            ("citation", cal.citation.into()),
        ]));
    }
    Ok(out)
}

fn stable_svg(
    wr_curve: Option<WrPlot<'_>>,
    rayleigh_curve: Option<&[RayleighCurvePoint]>,
    clumped_pts: &[(f64, f64, String)],
) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>"
    );

    if let Some(WrPlot {
        points: pts,
        dual_hd,
    }) = wr_curve.filter(|w| !w.points.is_empty())
    {
        let (x_label, y_label, title) = if dual_hd {
            (
                "Rock delta18O (permil)",
                "Rock deltaD (permil)",
                "Taylor (1977) Dual-Isotope Water-Rock Trajectory",
            )
        } else {
            (
                "Water-Rock Mass Ratio (W/R)",
                "Rock delta (permil)",
                "Taylor (1977) Open vs. Closed Water-Rock Exchange",
            )
        };
        let (xmin, xmax) = if dual_hd {
            padded_range(pts.iter().map(|p| p.0), (-5.0, 15.0))
        } else {
            padded_range(pts.iter().map(|p| p.0), (0.0, 10.0))
        };
        let (ymin, ymax) = if dual_hd {
            padded_range(pts.iter().map(|p| p.1), (-150.0, 0.0))
        } else {
            padded_range(pts.iter().flat_map(|p| [p.1, p.2]), (-10.0, 10.0))
        };
        let sx = |x: f64| pad_l + (x - xmin) / (xmax - xmin) * pw;
        let sy = |y: f64| pad_t + ph - (y - ymin) / (ymax - ymin) * ph;
        draw_frame(
            &mut out,
            (w, h, pad_l, pad_t, pw, ph),
            title,
            x_label,
            y_label,
            (xmin, xmax, ymin, ymax),
        );
        if dual_hd {
            let mut path = String::new();
            for (i, &(x, y, _)) in pts.iter().enumerate() {
                let cmd = if i == 0 { "M" } else { "L" };
                let _ = write!(path, " {cmd} {:.2} {:.2}", sx(x), sy(y));
            }
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"none\" stroke=\"#0d5c75\" stroke-width=\"2.2\"/>",
                path.trim()
            );
        } else {
            let mut p_closed = String::new();
            let mut p_open = String::new();
            for (i, &(wr, dc, do_)) in pts.iter().enumerate() {
                let cmd = if i == 0 { "M" } else { "L" };
                let _ = write!(p_closed, " {cmd} {:.2} {:.2}", sx(wr), sy(dc));
                let _ = write!(p_open, " {cmd} {:.2} {:.2}", sx(wr), sy(do_));
            }
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"none\" stroke=\"#0d5c75\" stroke-width=\"2.2\"/>\
                 <path d=\"{}\" fill=\"none\" stroke=\"#b34926\" stroke-width=\"2.0\" stroke-dasharray=\"5,3\"/>",
                p_closed.trim(),
                p_open.trim()
            );
        }
    } else if let Some(pts) = rayleigh_curve.filter(|p| !p.is_empty()) {
        let (xmin, xmax) = (0.0_f64, 1.0_f64);
        let (ymin, ymax) = padded_range(pts.iter().flat_map(|p| [p.1, p.2, p.3]), (-30.0, 10.0));
        let sx = |x: f64| pad_l + (x - xmin) / (xmax - xmin) * pw;
        let sy = |y: f64| pad_t + ph - (y - ymin) / (ymax - ymin) * ph;
        draw_frame(
            &mut out,
            (w, h, pad_l, pad_t, pw, ph),
            "Rayleigh Distillation vs. Closed Equilibrium",
            "Remaining Reactant Fraction (f)",
            "delta (permil)",
            (xmin, xmax, ymin, ymax),
        );
        let mut pr = String::new();
        let mut pc = String::new();
        for (i, &(f, dr, _, dc)) in pts.iter().enumerate() {
            let cmd = if i == 0 { "M" } else { "L" };
            let _ = write!(pr, " {cmd} {:.2} {:.2}", sx(f), sy(dr));
            let _ = write!(pc, " {cmd} {:.2} {:.2}", sx(f), sy(dc));
        }
        let _ = write!(
            out,
            "<path d=\"{}\" fill=\"none\" stroke=\"#0d5c75\" stroke-width=\"2.2\"/>\
             <path d=\"{}\" fill=\"none\" stroke=\"#b34926\" stroke-width=\"2.0\" stroke-dasharray=\"5,3\"/>",
            pr.trim(),
            pc.trim()
        );
    } else {
        let (xmin, xmax) = padded_range(clumped_pts.iter().map(|p| p.0), (0.0, 200.0));
        let (ymin, ymax) = padded_range(clumped_pts.iter().map(|p| p.1), (0.2, 0.8));
        let sx = |x: f64| pad_l + (x - xmin) / (xmax - xmin) * pw;
        let sy = |y: f64| pad_t + ph - (y - ymin) / (ymax - ymin) * ph;
        draw_frame(
            &mut out,
            (w, h, pad_l, pad_t, pw, ph),
            "Clumped Isotope (Delta47) Paleothermometry",
            "Temperature (C)",
            "Delta47 (permil I-CDES)",
            (xmin, xmax, ymin, ymax),
        );
        for (t, d47, lbl) in clumped_pts {
            let _ = write!(
                out,
                "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"4.2\" fill=\"#0d5c75\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>\
                 <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"10\" fill=\"#2c3e50\">{}</text>",
                sx(*t),
                sy(*d47),
                sx(*t) + 6.0,
                sy(*d47) - 5.0,
                xml_escape(lbl)
            );
        }
    }

    out.push_str("</svg>");
    out
}

fn draw_frame(
    out: &mut String,
    geom: (f64, f64, f64, f64, f64, f64),
    title: &str,
    x_label: &str,
    y_label: &str,
    bounds: (f64, f64, f64, f64),
) {
    let (w, h, pad_l, pad_t, pw, ph) = geom;
    let (xmin, xmax, ymin, ymax) = bounds;
    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">{}</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">{}</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">{}</text>\
         <text x=\"{pad_l}\" y=\"{:.1}\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{xmin:.2}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{xmax:.2}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{ymin:.2}</text>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#57606a\">{ymax:.2}</text>",
        0.5 * w,
        xml_escape(title),
        pad_l + 0.5 * pw,
        h - 12.0,
        xml_escape(x_label),
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
        xml_escape(y_label),
        pad_t + ph + 14.0,
        pad_l + pw,
        pad_t + ph + 14.0,
        pad_l - 6.0,
        pad_t + ph,
        pad_l - 6.0,
        pad_t + 9.0,
    );
}

pub(crate) fn analyze_stable(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "stable isotope analysis",
        &[
            "source",
            "conversions",
            "fractionation_pairs",
            "thermometry",
            "rayleigh",
            "water_rock",
            "clumped",
        ],
    )?;
    label(request, "source")?;

    let conv = request
        .get("conversions")
        .map(|v| list(v, "conversions", 1, 5000).and_then(process_conversions))
        .transpose()?;
    let fracs = request
        .get("fractionation_pairs")
        .map(|v| list(v, "fractionation pairs", 1, 500).and_then(process_fractionations))
        .transpose()?;
    let therm = request
        .get("thermometry")
        .map(|v| list(v, "thermometry pairs", 1, 500).and_then(process_thermometry))
        .transpose()?;
    let rayleigh = request.get("rayleigh").map(process_rayleigh).transpose()?;
    let water_rock = request
        .get("water_rock")
        .map(process_water_rock)
        .transpose()?;
    let clumped = request
        .get("clumped")
        .map(|v| list(v, "clumped isotope samples", 1, 5000).and_then(process_clumped))
        .transpose()?;

    if conv.is_none()
        && fracs.is_none()
        && therm.is_none()
        && rayleigh.is_none()
        && water_rock.is_none()
        && clumped.is_none()
    {
        return Err(
            "Provide at least one of conversions, fractionation_pairs, thermometry, rayleigh, water_rock, or clumped."
                .into(),
        );
    }

    let wr_for_svg = water_rock.as_ref().map(|(v, curve)| WrPlot {
        points: curve.as_slice(),
        dual_hd: matches!(v.get("dual_isotope_hd_enabled"), Some(Value::Bool(true))),
    });
    let ray_for_svg = rayleigh.as_ref().map(|(_, c)| c.as_slice());
    let clumped_pts: Vec<(f64, f64, String)> = clumped
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|row| {
            Some((
                row.get("temperature_c")?.number()?,
                row.get("delta47_permil")?.number()?,
                row.get("id")?.text()?.to_owned(),
            ))
        })
        .collect();
    let svg = stable_svg(wr_for_svg, ray_for_svg, &clumped_pts);

    let mut out = Vec::new();
    if let Some(items) = conv {
        out.push(("conversions", Value::Array(items)));
    }
    if let Some(items) = fracs {
        out.push(("fractionation_pairs", Value::Array(items)));
    }
    if let Some(items) = therm {
        out.push(("thermometry", Value::Array(items)));
    }
    if let Some((v, _)) = rayleigh {
        out.push(("rayleigh", v));
    }
    if let Some((v, _)) = water_rock {
        out.push(("water_rock", v));
    }
    if let Some(items) = clumped {
        out.push(("clumped", Value::Array(items)));
    }
    out.push(("svg", svg.into()));

    Ok(receipt(STABLE_FORMAT, request, Value::object(out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpdb_vsmow_roundtrip_and_fractionation_library_domain_checks() {
        let spec = lookup_pair("calcite-water-o").unwrap();
        let (k25, alpha25) = eval_pair_at_temp(spec, 25.0).unwrap();
        let expected_k25 = 18.03 * (1000.0 / 298.15) - 32.42;
        assert!((k25 - expected_k25).abs() < 1e-12);
        assert!((k25 - 28.053).abs() < 0.002);
        assert!((alpha25 - exp(expected_k25 / 1000.0)).abs() < 1e-12);

        // Domain bound check rejects out-of-range temperature explicitly
        assert!(eval_pair_at_temp(spec, 80.0).is_err());

        // Exact VPDB <-> VSMOW round-trip and Rayleigh mass balance
        let req = crate::json::parse(
            r#"{
              "source": "stable test",
              "conversions": [
                {"id": "c1", "delta18o_vpdb": 0.0, "deltad_vsmow": 10.0},
                {"id": "c2", "delta18o_vsmow": 30.91}
              ],
              "rayleigh": {
                "initial_delta_permil": -10.0,
                "alpha": 1.0085,
                "fractions": [1.0, 0.7, 0.4, 0.1]
              },
              "water_rock": {
                "initial_rock_delta_permil": 8.0,
                "initial_water_delta_permil": -12.0,
                "delta_rock_water_permil": 3.0,
                "final_rock_delta_permil": 2.0
              },
              "clumped": [
                {"id": "k1", "delta47_permil": 0.5938525661445875, "delta47_1sigma": 0.01, "carbonate_delta18o_vpdb": -5.0}
              ]
            }"#,
        )
        .unwrap();
        let out = analyze_stable(&req).unwrap();
        let res = out.get("result").unwrap();
        let Value::Array(conv) = res.get("conversions").unwrap() else {
            panic!("expected conversions");
        };
        assert!(
            (conv[0]
                .get("delta18o_vsmow_converted")
                .unwrap()
                .number()
                .unwrap()
                - 30.91)
                .abs()
                < 1e-12
        );
        assert!(
            conv[1]
                .get("delta18o_vpdb_converted")
                .unwrap()
                .number()
                .unwrap()
                .abs()
                < 1e-12
        );

        let Value::Array(ray) = res.get("rayleigh").unwrap().get("points").unwrap() else {
            panic!("expected rayleigh points");
        };
        for row in ray {
            assert!(
                row.get("rayleigh_mass_balance_residual")
                    .unwrap()
                    .number()
                    .unwrap()
                    .abs()
                    < 1e-10
            );
            assert!(
                row.get("closed_mass_balance_residual")
                    .unwrap()
                    .number()
                    .unwrap()
                    .abs()
                    < 1e-10
            );
        }

        let inv = res.get("water_rock").unwrap().get("inverted_wr").unwrap();
        let c_wr: f64 = inv.get("closed_wr").unwrap().number().unwrap();
        let o_wr = inv.get("open_wr").unwrap().number().unwrap();
        assert!((o_wr - (1.0 + c_wr).ln()).abs() < 1e-10);

        let Value::Array(clumped) = res.get("clumped").unwrap() else {
            panic!("expected clumped");
        };
        assert!((clumped[0].get("temperature_c").unwrap().number().unwrap() - 25.0).abs() < 1e-9);
    }
}
