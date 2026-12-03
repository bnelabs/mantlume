//! Audit a quantitative claim against all reserved, replayed predictions.

mod robustness;

use super::{COMPARISON, digest, hypotheses, rows};
use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    packs::Pack,
    research::{bounded, count, receipt},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FORMAT: &str = "palikoi-scientific-claim-audit/1";

fn prediction<'a>(hypothesis: &'a Value, id: &str) -> Result<&'a Value, String> {
    rows(field(hypothesis, "metrics")?, "residuals")
        .iter()
        .find(|row| row.get("validation_id").and_then(Value::text) == Some(id))
        .ok_or_else(|| format!("Missing reserved prediction {id}."))
}

fn waic(hypothesis: &Value) -> Option<f64> {
    hypothesis
        .get("bayesian")?
        .get("inference")?
        .get("fit_waic")?
        .number()
}

fn uncertainty_margin(null_residual: f64, alternative: f64, target: f64) -> (f64, f64) {
    let factor = 1.0 - target;
    let center = alternative - factor * null_residual;
    let margin =
        |offset: f64| (alternative - offset).powi(2) - factor * (null_residual - offset).powi(2);
    let (left, right) = (margin(-1.0), margin(1.0));
    let minimum = if target > 0.0 {
        margin((center / target).clamp(-1.0, 1.0))
    } else {
        left.min(right)
    };
    (minimum, left.max(right))
}

struct Criterion {
    reduction: f64,
    residual_limit: f64,
    minimum_streams: usize,
}

fn assemble(request: &Value, comparison: &Value, sobol: Option<&Value>) -> Result<Value, String> {
    let statement = label(request, "statement")?;
    let baseline = label(request, "null_hypothesis")?;
    let proposed = label(request, "alternative_hypothesis")?;
    if baseline == proposed {
        return Err("Choose distinct null and alternative hypotheses.".into());
    }
    let get_hypothesis = |id| {
        rows(comparison, "hypotheses")
            .iter()
            .find(|row| row.get("id").and_then(Value::text) == Some(id))
            .ok_or_else(|| format!("Missing verified hypothesis {id}."))
    };
    let null = get_hypothesis(baseline)?;
    let alternative = get_hypothesis(proposed)?;
    let criteria = field(request, "criteria")?;
    fields(
        criteria,
        "claim falsification criteria",
        &[
            "minimum_relative_error_reduction",
            "maximum_standardized_residual",
            "minimum_independent_streams",
        ],
    )?;
    let criteria = Criterion {
        reduction: bounded(criteria, "minimum_relative_error_reduction", 0.0, 1.0)?,
        residual_limit: bounded(criteria, "maximum_standardized_residual", 0.01, 20.0)?,
        minimum_streams: count(criteria, "minimum_independent_streams", 1, 64)?,
    };
    let suite = field(field(comparison, "plan")?, "suite")?;
    let pinned: BTreeMap<_, _> = rows(suite, "validation")
        .iter()
        .map(|row| Ok((label(row, "id")?, row)))
        .collect::<Result<_, String>>()?;
    let mut streams = BTreeMap::new();
    let mut unique = BTreeSet::new();
    for stream in list(
        field(request, "evidence_streams")?,
        "independently sourced evidence streams",
        1,
        64,
    )? {
        fields(
            stream,
            "evidence stream",
            &["id", "source", "validation_ids"],
        )?;
        let title = label(stream, "id")?;
        let source = label(stream, "source")?;
        if !unique.insert(title) {
            return Err(format!("Repeated evidence stream {title}."));
        }
        for id in list(field(stream, "validation_ids")?, "validation IDs", 1, 256)? {
            let id = id.text().ok_or("Use string validation IDs.")?;
            if !pinned.contains_key(id) || streams.insert(id, (title, source)).is_some() {
                return Err(format!(
                    "Each reserved observation needs exactly one declared stream. Check {id}."
                ));
            }
        }
    }
    if streams.len() != pinned.len() {
        return Err("Assign a declared evidence stream to every reserved observation.".into());
    }
    let mut disconfirming = Vec::new();
    let mut trace = Vec::new();
    let mut agreeing = BTreeSet::new();
    let mut sums = [0.0; 2];
    let mut margins = [0.0; 2];
    let mut scored = 0;
    let mut missing = 0;
    for (id, observed) in pinned {
        let (stream, citation) = streams[id];
        let under_null = prediction(null, id)?;
        let under_alternative = prediction(alternative, id)?;
        let a = field(under_alternative, "predicted")?;
        let n = field(under_null, "predicted")?;
        let reference = field(under_alternative, "observed")?;
        let reason = match (reference, n, a) {
            (Value::Bool(measured), Value::Bool(null), Value::Bool(alternative)) => {
                if measured != alternative {
                    Some("modeled phase presence disagrees with the reserved observation")
                } else {
                    if measured != null {
                        agreeing.insert(stream);
                    }
                    None
                }
            }
            (Value::Number(measured), _, _) if n.number().is_some() && a.number().is_some() => {
                let sigma = number(observed, "sigma")?;
                let n = (number(under_null, "predicted")? - measured) / sigma;
                let a = (number(under_alternative, "predicted")? - measured) / sigma;
                sums[0] += n * n;
                sums[1] += a * a;
                let (lower, upper) = uncertainty_margin(n, a, criteria.reduction);
                margins[0] += lower;
                margins[1] += upper;
                scored += 1;
                if a.abs() > criteria.residual_limit {
                    Some("alternative prediction exceeds the prescribed analytical residual")
                } else if a.abs() > n.abs() {
                    Some("the reserved observation favors the null prediction")
                } else {
                    if a.abs() < n.abs() {
                        agreeing.insert(stream);
                    }
                    None
                }
            }
            _ => {
                missing += 1;
                Some("one or both hypothesis predictions are unavailable")
            }
        };
        let record = Value::object([
            ("validation_id", id.into()),
            ("evidence_stream", stream.into()),
            ("stream_source", citation.into()),
            ("original_observation", observed.clone()),
            ("observation_sha256", digest(observed).into()),
            ("null_prediction", under_null.clone()),
            ("alternative_prediction", under_alternative.clone()),
            (
                "disconfirming_reason",
                reason.map_or(Value::Null, Value::from),
            ),
        ]);
        if reason.is_some() {
            disconfirming.push(record.clone());
        }
        trace.push(record);
    }
    let estimate = (sums[0] > 0.0 && scored > 0).then(|| 1.0 - sums[1] / sums[0]);
    let status = if estimate.is_none() || missing > 0 || unique.len() < criteria.minimum_streams {
        "underdetermined"
    } else if margins[0] > 0.0 {
        "falsified"
    } else if !disconfirming.is_empty() {
        "contested"
    } else if margins[1] <= 0.0 && agreeing.len() >= criteria.minimum_streams {
        "strongly-supported"
    } else if estimate.is_some_and(|effect| effect >= criteria.reduction) {
        "moderately-supported"
    } else {
        "underdetermined"
    };
    let rmse = |sum: f64| {
        if scored > 0 {
            (sum / f64::from(scored)).sqrt().into()
        } else {
            Value::Null
        }
    };
    let mut audit = Value::object([
        ("statement", statement.into()), ("classification", status.into()), ("comparison_sha256", digest(comparison).into()),
        ("declared_streams", (unique.len() as f64).into()), ("improved_streams", (agreeing.len() as f64).into()),
        ("relative_standardized_squared_error_reduction", estimate.map_or(Value::Null, Value::from)),
        ("held_out_standardized_error", Value::object([
            ("count", f64::from(scored).into()), ("null_rmse", rmse(sums[0])),
            ("alternative_rmse", rmse(sums[1])), ("missing_predictions", f64::from(missing).into()),
        ])),
        ("alternative_minus_null_waic", waic(alternative).zip(waic(null)).map_or(Value::Null, |(a, n)| (a - n).into())),
        ("analytical_robustness", Value::object([
            ("scope", "Independent intervals from minus to plus one reported standard deviation per numeric observation".into()),
            ("minimum_threshold_excess", if scored > 0 { margins[0].into() } else { Value::Null }),
            ("maximum_threshold_excess", if scored > 0 { margins[1].into() } else { Value::Null }),
            ("passes_every_perturbation", Value::Bool(scored > 0 && margins[1] <= 0.0)),
        ])),
        ("verified_sobol_receipt", sobol.cloned().unwrap_or(Value::Null)),
        ("disconfirming_evidence", Value::Array(disconfirming)), ("traceability", Value::Array(trace)),
    ]);
    if let (Some(assumption), Value::Object(audit)) = (request.get("bayes_factor"), &mut audit) {
        fields(assumption, "Bayes factor model", &["likelihood", "source"])?;
        if label(assumption, "likelihood")? != "independent-reported-gaussian" {
            return Err(
                "Select independent-reported-gaussian for the matched numeric observations.".into(),
            );
        }
        let log_factor = (0.5 * (sums[0] - sums[1]))
            .is_finite()
            .then(|| 0.5 * (sums[0] - sums[1]));
        let log_factor = log_factor.filter(|_| scored > 0 && missing == 0);
        audit.insert("bayes_factor".into(), Value::object([
            ("method", "fixed-forward-model-held-out-gaussian/v1".into()),
            ("assumption_source", label(assumption, "source")?.into()),
            ("scope", "Matched numeric held-out records with independent reported Gaussian errors and point priors on the declared forward predictions.".into()),
            ("numeric_observations", f64::from(scored).into()),
            ("log_alternative_over_null", log_factor.map_or(Value::Null, Value::from)),
            ("alternative_over_null", log_factor.map(f64::exp).filter(|value| value.is_finite() && *value > 0.0).map_or(Value::Null, Value::from)),
        ]));
    }
    Ok(audit)
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "claim request",
        &[
            "statement",
            "null_hypothesis",
            "alternative_hypothesis",
            "comparison",
            "criteria",
            "evidence_streams",
            "sobol_receipt",
            "parameter_robustness",
            "bayes_factor",
        ],
    )?;
    let comparison = field(request, "comparison")?;
    if label(comparison, "format")? != COMPARISON {
        return Err(format!("Use a verified {COMPARISON} as the comparison."));
    }
    let comparison = hypotheses::replay(comparison, installed)?;
    let sobol = request
        .get("sobol_receipt")
        .map(|saved| -> Result<Value, String> {
            if label(saved, "format")? != crate::uq::SOBOL {
                return Err("Use a Sobol sensitivity receipt.".into());
            }
            crate::research::replay(saved, installed)?
                .ok_or_else(|| "The Sobol receipt could not be verified.".into())
        })
        .transpose()?;
    let mut result = assemble(request, &comparison, sobol.as_ref())?;
    if let (Some(specification), Value::Object(fields)) =
        (request.get("parameter_robustness"), &mut result)
    {
        fields.insert(
            "parameter_robustness".into(),
            robustness::evaluate(specification, request, &comparison, installed)?,
        );
    }
    Ok(receipt(FORMAT, request, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytic_robustness_interval_matches_grid_and_tests_interior_extremum() {
        let (lower, upper) = uncertainty_margin(4.5, 2.1, 0.6);
        let grid: Vec<_> = (0..=20_000)
            .map(|i| {
                let x = -1.0 + f64::from(i) / 10_000.0;
                (2.1 - x).powi(2) - 0.4 * (4.5 - x).powi(2)
            })
            .collect();
        assert!((upper - grid.iter().copied().fold(f64::NEG_INFINITY, f64::max)).abs() < 1e-12);
        assert!((lower - grid.iter().copied().fold(f64::INFINITY, f64::min)).abs() < 1e-12);
    }
}
