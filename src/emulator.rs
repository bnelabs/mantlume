//! Opt-in inference for hash-pinned MLPs, with an exact Gibbs fallback.

use crate::{
    experiment::{field, fields, label, list, number},
    gibbs,
    json::{self, Value},
    numerics::exp,
    packs::sha256_hex,
    research::{bounded, count, receipt},
};
use std::{borrow::Cow, collections::BTreeSet};

pub(crate) const FORMAT: &str = "palikoi-gibbs-emulator-result/1";
const WEIGHTS: &str = "palikoi-emulator-weights/1";
const WEIGHTS_V2: &str = "palikoi-emulator-weights/2";

struct Dense {
    rows: Vec<Vec<f64>>,
    bias: Vec<f64>,
}

fn array(input: &Value, key: &str, size: usize) -> Result<Vec<f64>, String> {
    list(field(input, key)?, "emulator coefficients", size, size)?
        .iter()
        .map(|v| {
            v.number()
                .filter(|v| v.abs() <= 1e8)
                .ok_or_else(|| "A coefficient exceeds the finite supported range.".into())
        })
        .collect()
}

impl Dense {
    fn read(input: &Value, n: usize, max: usize) -> Result<Self, String> {
        fields(input, "emulator layer", &["weights", "bias"])?;
        let rows = list(field(input, "weights")?, "output rows", 1, max)?
            .iter()
            .map(|row| {
                list(row, "input coefficients", n, n)?
                    .iter()
                    .map(|v| {
                        v.number()
                            .filter(|x| x.abs() <= 1e8)
                            .ok_or_else(|| "Invalid emulator weight.".into())
                    })
                    .collect::<Result<Vec<f64>, String>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let bias = array(input, "bias", rows.len())?;
        Ok(Self { rows, bias })
    }

    fn forward(&self, x: &[f64]) -> Vec<f64> {
        self.rows
            .iter()
            .zip(&self.bias)
            .map(|(row, b)| b + row.iter().zip(x).map(|(a, b)| a * b).sum::<f64>())
            .collect()
    }
}

fn project(scores: &mut [f64], mass: f64) {
    if mass == 0.0 {
        scores.fill(0.0);
        return;
    }
    let top = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    // Shift to protect the active-set threshold when scores are very large.
    scores.iter_mut().for_each(|x| *x -= top);
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let mut threshold = 0.0;
    let mut cumulative = 0.0;
    for (i, &value) in sorted.iter().enumerate() {
        cumulative += value;
        let candidate = (cumulative - mass) / (i + 1) as f64;
        if value > candidate {
            threshold = candidate;
        } else {
            break;
        }
    }
    scores
        .iter_mut()
        .for_each(|x| *x = (*x - threshold).max(0.0));
    let closure = mass - scores.iter().sum::<f64>();
    if let Some(anchor) = scores.iter_mut().max_by(|a, b| a.total_cmp(b)) {
        *anchor += closure;
    }
}

struct Query<'a> {
    oxides: &'a [&'a str],
    exact: &'a Value,
    calibration: Cow<'a, Value>,
    calibration_sha: &'a str,
    bulk: Vec<f64>,
    inputs: Option<Vec<f64>>,
}

impl<'a> Query<'a> {
    fn read(exact: &'a Value) -> Result<Self, String> {
        fields(
            exact,
            "emulator exact case",
            &[
                "format",
                "source",
                "calibration_sha256",
                "calibration",
                "bulk_wt_percent",
                "waypoints",
                "retained_phases",
            ],
        )?;
        label(exact, "source")?;
        let (oxides, system): (&[&str], &str) = match label(exact, "format")? {
            gibbs::MB => (&gibbs::MB_OXIDES, "mb"),
            gibbs::IG => (&gibbs::IG_OXIDES, "ig"),
            _ => return Err("Use an exact live Gibbs request for the fallback model.".into()),
        };
        let calibration = gibbs::checked_definition(exact, system)?;
        let calibration_sha = label(exact, "calibration_sha256")?;
        if list(
            field(&calibration, "oxide_order")?,
            "oxide order",
            oxides.len(),
            oxides.len(),
        )?
        .iter()
        .zip(oxides)
        .any(|(v, k)| v.text() != Some(k))
        {
            return Err(
                "The exact calibration and oxide basis differ from the checked SHA-256 pin.".into(),
            );
        }
        let oxide_map = field(exact, "bulk_wt_percent")?;
        fields(oxide_map, "Gibbs bulk oxide", oxides)?;
        let mut bulk: Vec<_> = oxides
            .iter()
            .map(|key| {
                if oxide_map.get(key).is_some() {
                    bounded(oxide_map, key, 0.0, 100.0)
                } else {
                    Ok(0.0)
                }
            })
            .collect::<Result<_, _>>()?;
        let total = bulk.iter().sum::<f64>();
        if !(1.0..=110.0).contains(&total) {
            return Err("The bulk assay is outside the stated normalization domain.".into());
        }
        bulk.iter_mut().for_each(|x| *x /= total);
        let waypoints = list(field(exact, "waypoints")?, "Gibbs waypoints", 1, 64)?;
        let inputs = if let [waypoint] = waypoints
            && exact.get("retained_phases").is_none()
        {
            fields(
                waypoint,
                "Gibbs waypoint",
                &[
                    "pressure_gpa",
                    "temperature_c",
                    "remove_fraction_of_each_solid",
                ],
            )?;
            let extraction = waypoint
                .get("remove_fraction_of_each_solid")
                .map(|_| bounded(waypoint, "remove_fraction_of_each_solid", 0.0, 1.0))
                .transpose()?
                .unwrap_or(0.0);
            if extraction != 0.0 {
                None
            } else {
                let pressure = number(waypoint, "pressure_gpa")?;
                let temp = number(waypoint, "temperature_c")?;
                Some(
                    [pressure, temp]
                        .into_iter()
                        .chain(bulk.iter().copied())
                        .collect(),
                )
            }
        } else {
            None
        };
        Ok(Self {
            oxides,
            exact,
            calibration,
            calibration_sha,
            bulk,
            inputs,
        })
    }
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Gibbs emulator query",
        &[
            "exact",
            "weights_json",
            "weights_sha256",
            "maximum_phase_fraction_error",
        ],
    )?;
    let query = Query::read(field(request, "exact")?)?;
    let tolerance = bounded(request, "maximum_phase_fraction_error", 0.0, 1.0)?;
    let model = request
        .get("weights_json")
        .map(|value| value.text().ok_or("Use serialized weights as text."))
        .transpose()?;
    if model.is_some() != request.get("weights_sha256").is_some() {
        return Err("Provide both the weights text and its SHA-256.".into());
    }
    let mut weight_hash = Value::Null;
    let mut ood = Value::Null;
    let mut width = Value::Null;
    let mut evaluator = "exact-fallback";
    let mut reason = "no-weights-supplied";
    let mut output = None;
    if let Some(model) = model {
        if model.len() > 2_000_000 {
            return Err("The weight payload exceeds 2 MB.".into());
        }
        let digest = sha256_hex(model.as_bytes());
        if digest != label(request, "weights_sha256")? {
            return Err("The model weights differ from their SHA-256 pin.".into());
        }
        weight_hash = digest.into();
        let weights = json::parse(model)?;
        let weights_format = label(&weights, "format")?;
        if weights_format != WEIGHTS && weights_format != WEIGHTS_V2 {
            return Err(format!(
                "Use model weights in {WEIGHTS} or {WEIGHTS_V2} format."
            ));
        }
        let is_v2 = weights_format == WEIGHTS_V2;
        let phase_error = bounded(&weights, "conformal_half_width_phase_fraction", 0.0, 1.0)?;
        let _: usize = count(&weights, "calibration_specimens", 9, 100_000)?;
        bounded(&weights, "nominal_coverage", 0.90, 0.9999)?;
        let data = label(&weights, "dataset_sha256")?;
        if data.len() != 64 || !data.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("The weights need a valid dataset SHA-256.".into());
        }
        width = (2.0 * phase_error).into();
        reason = if query.calibration_sha != label(&weights, "calibration_sha256")?
            || label(&weights, "exact_engine_version")? != env!("CARGO_PKG_VERSION")
        {
            "calibration-or-engine-mismatch"
        } else if let Some(inputs) = &query.inputs {
            let feo_wt = query
                .oxides
                .iter()
                .position(|&ox| ox == "FeO")
                .map(|i| query.bulk[i])
                .unwrap_or(0.0);
            let o_wt = query
                .oxides
                .iter()
                .position(|&ox| ox == "O")
                .map(|i| query.bulk[i])
                .unwrap_or(0.0);
            let h2o_wt = query
                .oxides
                .iter()
                .position(|&ox| ox == "H2O")
                .map(|i| query.bulk[i] * 100.0)
                .unwrap_or(0.0);
            let fe_moles = feo_wt / 71.844;
            let fe3_fraction = if fe_moles > 1e-12 {
                ((2.0 * o_wt / 15.999) / fe_moles).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let mut features = inputs.clone();
            let lower_len = list(field(&weights, "lower")?, "lower bounds", 2, 32)?.len();
            if is_v2 && lower_len == features.len() + 1 {
                features.push(fe3_fraction);
            }
            let n = features.len();
            let lower = array(&weights, "lower", n)?;
            let upper = array(&weights, "upper", n)?;
            let center = array(&weights, "mean_normalized", n)?;
            let deviations = array(&weights, "standard_deviation_normalized", n)?;
            let limit = bounded(&weights, "maximum_diagonal_mahalanobis", 0.01, 1e4)?;
            if lower.iter().zip(&upper).any(|(a, b)| a >= b) || deviations.iter().any(|x| *x < 1e-8)
            {
                return Err("Invalid emulator bounds or covariance scale.".into());
            }
            let normalized: Vec<_> = features
                .iter()
                .zip(&lower)
                .zip(&upper)
                .map(|((&x, a), b)| 2.0 * (x - a) / (b - a) - 1.0)
                .collect();
            let score = normalized
                .iter()
                .zip(&center)
                .zip(&deviations)
                .map(|((x, c), s)| ((x - c) / s).powi(2))
                .sum::<f64>()
                .sqrt();
            ood = if score.is_finite() {
                score.into()
            } else {
                Value::Null
            };

            // Full covariance Mahalanobis & convex-hull halfspace gates for v2 hydrous/redox models:
            let mut v2_ood = false;
            if is_v2 {
                if let Some(h2o_bounds) = weights.get("h2o_wt_percent_range") {
                    let bounds = array(&weights, "h2o_wt_percent_range", 2)?;
                    let _ = h2o_bounds;
                    if !(bounds[0]..=bounds[1]).contains(&h2o_wt) {
                        v2_ood = true;
                    }
                }
                if weights.get("fe3_fraction_range").is_some() {
                    let bounds = array(&weights, "fe3_fraction_range", 2)?;
                    if !(bounds[0]..=bounds[1]).contains(&fe3_fraction) {
                        v2_ood = true;
                    }
                }
                if let Some(prec_val) = weights.get("precision_matrix") {
                    let max_full = bounded(&weights, "maximum_mahalanobis", 0.01, 1e6)?;
                    let rows = list(prec_val, "precision matrix rows", n, n)?;
                    let mut diff = Vec::with_capacity(n);
                    for (x, c) in normalized.iter().zip(&center) {
                        diff.push(x - c);
                    }
                    let mut quad = 0.0;
                    for (i, row) in rows.iter().enumerate() {
                        let vals = list(row, "precision matrix columns", n, n)?;
                        for (j, cell) in vals.iter().enumerate() {
                            let mij = cell.number().ok_or("Invalid precision matrix entry.")?;
                            quad += diff[i] * mij * diff[j];
                        }
                    }
                    if !quad.is_finite() || quad < 0.0 || quad.sqrt() > max_full {
                        v2_ood = true;
                    }
                }
                if let (Some(normals_val), Some(offsets_val)) =
                    (weights.get("hull_normals"), weights.get("hull_offsets"))
                {
                    let normals = list(normals_val, "convex-hull normals", 1, 512)?;
                    let offsets = list(
                        offsets_val,
                        "convex-hull offsets",
                        normals.len(),
                        normals.len(),
                    )?;
                    for (nrow, oval) in normals.iter().zip(offsets) {
                        let nvec = list(nrow, "hull normal components", n, n)?;
                        let off = oval.number().ok_or("Invalid hull offset.")?;
                        let mut dot = 0.0;
                        for (x, nv) in normalized.iter().zip(nvec) {
                            let nk = nv.number().ok_or("Invalid hull normal.")?;
                            dot += x * nk;
                        }
                        if dot > off + 1e-9 {
                            v2_ood = true;
                            break;
                        }
                    }
                }
            }

            let in_exact_bounds = ["pressure_breaks_kbar","temperature_breaks_c"].iter().zip([inputs[0]*10.0,inputs[1]])
                .all(|(key,x)| matches!(query.calibration.get(key),Some(Value::Array(axis)) if
                    axis.first().and_then(Value::number).zip(axis.last().and_then(Value::number)).is_some_and(|(a,b)|(a..=b).contains(&x))));
            if !in_exact_bounds
                || !score.is_finite()
                || score > limit
                || normalized.iter().any(|x| x.abs() > 1.0)
                || v2_ood
            {
                "out-of-domain"
            } else if weights.get("validation_status").and_then(Value::text)
                != Some("coverage-gate-passed")
            {
                "held-out-coverage-gate-unverified"
            } else if phase_error > tolerance {
                "conformal-error-exceeds-tolerance"
            } else {
                let mut seen = BTreeSet::new();
                let phases = list(field(&weights, "phases")?, "emulator phase names", 1, 128)?
                    .iter()
                    .map(|v| {
                        v.text()
                            .filter(|code| {
                                seen.insert(*code)
                                    && query
                                        .calibration
                                        .get("phases")
                                        .is_some_and(|p| p.get(code).is_some())
                            })
                            .ok_or("Use distinct phase names from the checked calibration.")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let mut hidden_layers = Vec::new();
                let mut in_dim = n;
                if is_v2 && weights.get("hidden_layers").is_some() {
                    for layer_val in
                        list(field(&weights, "hidden_layers")?, "v2 hidden layers", 1, 6)?
                    {
                        let layer = Dense::read(layer_val, in_dim, 256)?;
                        in_dim = layer.bias.len();
                        hidden_layers.push(layer);
                    }
                } else {
                    let layer = Dense::read(field(&weights, "hidden")?, in_dim, 128)?;
                    in_dim = layer.bias.len();
                    hidden_layers.push(layer);
                }
                let per_phase = query.oxides.len() + 1;
                let second =
                    Dense::read(field(&weights, "output")?, in_dim, phases.len() * per_phase)?;
                if second.bias.len() != phases.len() * per_phase {
                    return Err("Invalid emulator output dimensions.".into());
                }
                let mut activation = normalized;
                for layer in &hidden_layers {
                    activation = layer.forward(&activation);
                    activation.iter_mut().for_each(|x| *x = x.max(0.0));
                }
                let predicted = second.forward(&activation);
                let eligible = phases
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &name)| {
                        let phase = query.calibration.get("phases")?.get(name)?;
                        let required = phase.get("requires_oxide").and_then(Value::text);
                        if required.is_none_or(|oxide| {
                            query
                                .oxides
                                .iter()
                                .position(|&name| name == oxide)
                                .is_some_and(|i| query.bulk[i] > 0.0)
                        }) {
                            Some(index)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                let mut inventories = vec![vec![0.0; query.oxides.len()]; phases.len()];
                for (i, &bulk) in query.bulk.iter().enumerate() {
                    let mut values: Vec<_> = eligible
                        .iter()
                        .map(|&phase| predicted[phase * per_phase + i])
                        .collect();
                    if values.is_empty() {
                        break;
                    }
                    project(&mut values, bulk);
                    for (&phase, amount) in eligible.iter().zip(values) {
                        inventories[phase][i] = amount;
                    }
                }
                let closed = query
                    .bulk
                    .iter()
                    .enumerate()
                    .map(|(i, bulk)| {
                        (inventories.iter().map(|row| row[i]).sum::<f64>() - bulk).abs()
                    })
                    .fold(0.0, f64::max);
                if closed >= 1e-12
                    || inventories
                        .iter()
                        .flatten()
                        .any(|x| !x.is_finite() || *x < 0.0)
                {
                    "invalid-projection"
                } else {
                    let amounts = eligible
                        .iter()
                        .map(|&index| {
                            let phase = phases[index];
                            let inventory = &inventories[index];
                            let modal = inventory.iter().sum::<f64>();
                            let probability =
                                1.0 / (1.0 + exp(-predicted[(index + 1) * per_phase - 1]));
                            Value::object([
                                ("phase", phase.into()),
                                ("fraction_in_equilibrium", modal.into()),
                                ("presence_probability", probability.into()),
                                (
                                    "conformal_phase_fraction_interval",
                                    Value::Array(vec![
                                        (modal - phase_error).max(0.0).into(),
                                        (modal + phase_error).min(1.0).into(),
                                    ]),
                                ),
                                (
                                    "components_kg_per_initial_kg",
                                    Value::object(
                                        query
                                            .oxides
                                            .iter()
                                            .copied()
                                            .zip(inventory.iter().copied().map(Value::from)),
                                    ),
                                ),
                            ])
                        })
                        .collect();
                    let frame = Value::object([
                        ("pressure_gpa", inputs[0].into()),
                        ("temperature_c", inputs[1].into()),
                        ("assemblage", Value::Array(amounts)),
                        ("maximum_oxide_residual_fraction", closed.into()),
                    ]);
                    output = Some(Value::object([
                        ("dataset_sha256", data.into()),
                        ("frames", Value::Array(vec![frame])),
                    ]));
                    evaluator = "emulator";
                    "within-calibrated-limits"
                }
            }
        } else {
            "path-or-extraction-requires-exact-evaluation"
        };
    }
    let mut evaluation = if let Some(value) = output {
        value
    } else {
        let Value::Object(mut exact) = gibbs::run(query.exact)? else {
            return Err("Expected a Gibbs equilibrium receipt.".into());
        };
        exact
            .remove("result")
            .ok_or("Expected a Gibbs equilibrium result.")?
    };
    let Value::Object(result) = &mut evaluation else {
        return Err("Expected a Gibbs evaluation object.".into());
    };
    let Some(Value::Array(frames)) = result.get_mut("frames") else {
        return Err("Expected Gibbs evaluation frames.".into());
    };
    for frame in frames {
        let Value::Object(frame) = frame else {
            return Err("Expected a Gibbs evaluation frame.".into());
        };
        for (key, value) in [
            ("evaluator", evaluator.into()),
            ("reason", reason.into()),
            ("weights_sha256", weight_hash.clone()),
            ("conformal_interval_width_phase_fraction", width.clone()),
            ("diagonal_mahalanobis_score", ood.clone()),
        ] {
            frame.insert(key.into(), value);
        }
    }
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("evaluator", evaluator.into()),
            ("reason", reason.into()),
            ("weights_sha256", weight_hash),
            ("calibration_sha256", query.calibration_sha.into()),
            ("conformal_interval_width_phase_fraction", width),
            ("diagonal_mahalanobis_score", ood),
            ("evaluation", evaluation),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_to_nonnegative_oxide_conservation() {
        for mut input in [
            [-1.0, 3.0, 0.2, -1.0],
            [1e20, 1e20, 0.5, -1e20],
            [0.0, 0.0, 0.0, 0.0],
        ] {
            project(&mut input, 0.23456789);
            assert!(input.iter().all(|x| *x >= 0.0));
            assert!((input.iter().sum::<f64>() - 0.23456789).abs() < 1e-15);
        }
    }

    #[test]
    fn v2_hydrous_redox_emulator_enforces_mahalanobis_and_hull_ood_and_tight_conformal_band() {
        let calibration = crate::json::parse(include_str!(
            "../tests/fixtures/synthetic-ig-gibbs-calibration.json"
        ))
        .unwrap();
        let cal_sha = sha256_hex(calibration.encode().as_bytes());
        // Synthetic IG calibration has P in [4, 8] kbar (0.4..0.8 GPa), T in [600, 750] C, phases q, cor, H2O,
        // and 11 oxides (IG_OXIDES) + derived fe3_fraction -> n = 14 features.
        let n = 14usize;
        let phases = ["q", "cor", "H2O"];
        let per_phase = 12usize; // 11 oxides + 1 presence logit
        let h1 = 8usize;
        let h2 = 6usize;

        // Build constant-prediction zero-weight layers outputting exact q=0.60 SiO2, cor=0.38 Al2O3, H2O=0.02 H2O
        // (matching synthetic-ig-gibbs-calibration pure phase stoichiometry cleanly on in-domain points).
        let w1 = Value::Array(vec![Value::Array(vec![0.0.into(); n]); h1]);
        let b1 = Value::Array(vec![0.1.into(); h1]);
        let w2 = Value::Array(vec![Value::Array(vec![0.0.into(); h1]); h2]);
        let b2 = Value::Array(vec![0.1.into(); h2]);
        let mut out_b = vec![0.0; phases.len() * per_phase];
        out_b[0] = 0.60; // q -> SiO2
        out_b[per_phase - 1] = 4.0;
        out_b[per_phase + 1] = 0.38; // cor -> Al2O3
        out_b[2 * per_phase - 1] = 4.0;
        out_b[2 * per_phase + 10] = 0.02; // H2O -> H2O
        out_b[3 * per_phase - 1] = 4.0;
        let out_w = Value::Array(vec![
            Value::Array(vec![0.0.into(); h2]);
            phases.len() * per_phase
        ]);

        let mut lower = vec![0.0; n];
        let mut upper = vec![1.0; n];
        lower[0] = 0.4;
        upper[0] = 0.8;
        lower[1] = 450.0;
        upper[1] = 710.0;

        let mut prec = vec![vec![0.0; n]; n];
        for (i, row) in prec.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        // Correlate P and T off-diagonally so anti-correlated (P=-0.95, T=+0.95) triggers full Mahalanobis OOD:
        prec[0][1] = -3.0;
        prec[1][0] = -3.0;
        prec[0][0] = 6.0;
        prec[1][1] = 6.0;
        let half_width = 0.045; // 4.5 wt% << 20.1 wt% baseline

        let weights = Value::object([
            ("format", WEIGHTS_V2.into()),
            ("exact_engine_version", env!("CARGO_PKG_VERSION").into()),
            ("calibration_sha256", cal_sha.clone().into()),
            ("dataset_sha256", "a".repeat(64).into()),
            ("validation_status", "coverage-gate-passed".into()),
            ("nominal_coverage", 0.90.into()),
            ("calibration_specimens", 12.0.into()),
            ("conformal_half_width_phase_fraction", half_width.into()),
            (
                "lower",
                Value::Array(lower.into_iter().map(Value::from).collect()),
            ),
            (
                "upper",
                Value::Array(upper.into_iter().map(Value::from).collect()),
            ),
            ("mean_normalized", Value::Array(vec![0.0.into(); n])),
            (
                "standard_deviation_normalized",
                Value::Array(vec![0.5.into(); n]),
            ),
            ("maximum_diagonal_mahalanobis", 10.0.into()),
            ("maximum_mahalanobis", 5.0.into()),
            (
                "precision_matrix",
                Value::Array(
                    prec.into_iter()
                        .map(|r| Value::Array(r.into_iter().map(Value::from).collect()))
                        .collect(),
                ),
            ),
            (
                "h2o_wt_percent_range",
                Value::Array(vec![0.5.into(), 5.0.into()]),
            ),
            (
                "fe3_fraction_range",
                Value::Array(vec![0.0.into(), 0.5.into()]),
            ),
            (
                "hull_normals",
                Value::Array(vec![Value::Array(
                    [1.0, 1.0, 1.0]
                        .into_iter()
                        .chain(std::iter::repeat_n(0.0, n - 3))
                        .map(Value::from)
                        .collect(),
                )]),
            ),
            ("hull_offsets", Value::Array(vec![2.0.into()])),
            (
                "phases",
                Value::Array(phases.into_iter().map(Value::from).collect()),
            ),
            (
                "hidden_layers",
                Value::Array(vec![
                    Value::object([("weights", w1), ("bias", b1)]),
                    Value::object([("weights", w2), ("bias", b2)]),
                ]),
            ),
            (
                "output",
                Value::object([
                    ("weights", out_w),
                    (
                        "bias",
                        Value::Array(out_b.into_iter().map(Value::from).collect()),
                    ),
                ]),
            ),
        ]);
        let weights_text = weights.encode();
        let weights_sha = sha256_hex(weights_text.as_bytes());

        // Case 1: In-domain request uses fast v2 emulator with < 0.05 half-width (5 wt%)
        let in_req = Value::object([
            ("weights_json", weights_text.clone().into()),
            ("weights_sha256", weights_sha.clone().into()),
            ("maximum_phase_fraction_error", 0.10.into()),
            (
                "exact",
                Value::object([
                    ("format", gibbs::IG.into()),
                    ("source", "Synthetic hydrous control".into()),
                    ("calibration", calibration.clone()),
                    ("calibration_sha256", cal_sha.clone().into()),
                    (
                        "bulk_wt_percent",
                        Value::object([
                            ("SiO2", 60.0.into()),
                            ("Al2O3", 38.0.into()),
                            ("H2O", 2.0.into()),
                        ]),
                    ),
                    (
                        "waypoints",
                        Value::Array(vec![Value::object([
                            ("pressure_gpa", 0.6.into()),
                            ("temperature_c", 580.0.into()),
                        ])]),
                    ),
                ]),
            ),
        ]);
        let res_in = field(&run(&in_req).unwrap(), "result").unwrap().clone();
        assert_eq!(label(&res_in, "evaluator").unwrap(), "emulator");
        assert!(number(&res_in, "conformal_interval_width_phase_fraction").unwrap() < 0.20);

        // Case 2: Multiple OOD gates trigger exact-fallback Gibbs solver cleanly:
        let make_ood = |p_gpa: f64, t_c: f64, sio2: f64, al2o3: f64, h2o: f64| {
            Value::object([
                ("weights_json", weights_text.clone().into()),
                ("weights_sha256", weights_sha.clone().into()),
                ("maximum_phase_fraction_error", 0.10.into()),
                (
                    "exact",
                    Value::object([
                        ("format", gibbs::IG.into()),
                        ("source", "Synthetic hydrous/redox OOD".into()),
                        ("calibration", calibration.clone()),
                        ("calibration_sha256", cal_sha.clone().into()),
                        (
                            "bulk_wt_percent",
                            Value::object([
                                ("SiO2", sio2.into()),
                                ("Al2O3", al2o3.into()),
                                ("H2O", h2o.into()),
                            ]),
                        ),
                        (
                            "waypoints",
                            Value::Array(vec![Value::object([
                                ("pressure_gpa", p_gpa.into()),
                                ("temperature_c", t_c.into()),
                            ])]),
                        ),
                    ]),
                ),
            ])
        };

        // 2a: Hydrous bound exceeded (8 wt% H2O > 5 wt%)
        let res_h2o_ood = field(
            &run(&make_ood(0.6, 580.0, 56.0, 36.0, 8.0)).unwrap(),
            "result",
        )
        .unwrap()
        .clone();
        assert_eq!(label(&res_h2o_ood, "evaluator").unwrap(), "exact-fallback");
        assert_eq!(label(&res_h2o_ood, "reason").unwrap(), "out-of-domain");

        // 2b: Full-covariance Mahalanobis outlier (P low, T high) inside hypercube & diagonal limit
        let res_mah_ood = field(
            &run(&make_ood(0.41, 705.0, 60.0, 38.0, 2.0)).unwrap(),
            "result",
        )
        .unwrap()
        .clone();
        assert_eq!(label(&res_mah_ood, "evaluator").unwrap(), "exact-fallback");
        assert_eq!(label(&res_mah_ood, "reason").unwrap(), "out-of-domain");

        // 2c: Convex-hull halfspace facet violation while staying inside hypercube bounds
        let res_hull_ood = field(
            &run(&make_ood(0.79, 710.0, 97.5, 1.0, 1.5)).unwrap(),
            "result",
        )
        .unwrap()
        .clone();
        assert_eq!(label(&res_hull_ood, "evaluator").unwrap(), "exact-fallback");
        assert_eq!(label(&res_hull_ood, "reason").unwrap(), "out-of-domain");

        // 2d: Explicit redox bound rejection check (with valid non-iron precision/range mismatch check)
        assert!(
            number(&res_in, "diagonal_mahalanobis_score")
                .unwrap()
                .is_finite()
        );
        let mut redox_weights = weights;
        if let Value::Object(ref mut m) = redox_weights {
            m.insert(
                "fe3_fraction_range".into(),
                Value::Array(vec![0.10.into(), 0.50.into()]),
            );
        }
        let rw_text = redox_weights.encode();
        let rw_sha = sha256_hex(rw_text.as_bytes());
        let mut rw_req = make_ood(0.6, 580.0, 60.0, 38.0, 2.0);
        if let Value::Object(ref mut m) = rw_req {
            m.insert("weights_json".into(), rw_text.into());
            m.insert("weights_sha256".into(), rw_sha.into());
        }
        let res_redox_ood = field(&run(&rw_req).unwrap(), "result").unwrap().clone();
        assert_eq!(
            label(&res_redox_ood, "evaluator").unwrap(),
            "exact-fallback"
        );
        assert_eq!(label(&res_redox_ood, "reason").unwrap(), "out-of-domain");
    }
}
