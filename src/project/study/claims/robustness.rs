//! Shared perturbations of fixed null and alternative models on all reserved rows.

use super::{bounded, count, digest, field, fields, label, list, number, rows};
use crate::{
    json::Value,
    packs::Pack,
    project::{self, study::sensitivity},
    uq::{Range, perturbations},
};
use std::collections::BTreeSet;

pub(super) fn evaluate(
    input: &Value,
    request: &Value,
    comparison: &Value,
    packs: &[&Pack],
) -> Result<Value, String> {
    fields(
        input,
        "claim perturbations",
        &["seed", "samples", "parameters"],
    )?;
    let seed = field(input, "seed")?
        .u64()
        .ok_or("Use an unsigned integer claim perturbation seed.")?;
    let count = count(input, "samples", 8, 128)?;
    if !count.is_power_of_two() {
        return Err("Use a power of two Sobol sample count.".into());
    }
    let suite = field(field(comparison, "plan")?, "suite")?;
    let hypotheses = ["null_hypothesis", "alternative_hypothesis"].map(|key| {
        let id = label(request, key)?;
        let row = rows(comparison, "hypotheses")
            .iter()
            .find(|row| row.get("id").and_then(Value::text) == Some(id))
            .ok_or("Claim perturbations need both verified hypothesis results.")?;
        let definition = rows(suite, "hypotheses")
            .iter()
            .find(|row| row.get("id").and_then(Value::text) == Some(id))
            .ok_or("Claim perturbations need both hypothesis definitions.")?;
        Ok::<_, String>((field(row, "project")?, field(definition, "changes")?))
    });
    let [null, alternative] = hypotheses;
    let hypotheses = [null?, alternative?];
    let frames = hypotheses
        .iter()
        .map(|(project, _)| field(project, "simulation").map(|sim| rows(sim, "frames").len()))
        .sum::<Result<usize, _>>()?;
    if frames * count > 24_000 {
        return Err("Reduce the number of samples or the size of the coupled paths used for claim perturbations.".into());
    }
    let mut seen = BTreeSet::new();
    let parameters = list(
        field(input, "parameters")?,
        "claim sensitivity parameters",
        1,
        5,
    )?
    .iter()
    .map(|row| {
        fields(
            row,
            "claim sensitivity parameter",
            &["key", "minimum", "maximum", "source"],
        )?;
        label(row, "source")?;
        let parameter = sensitivity(label(row, "key")?)?;
        if !seen.insert(parameter.key)
            || hypotheses
                .iter()
                .any(|(_, fixed)| fixed.get(parameter.key).is_some())
        {
            return Err("Use distinct perturbations that neither hypothesis fixes.".into());
        }
        let low = bounded(row, "minimum", parameter.min, parameter.max)?;
        let high = bounded(row, "maximum", low, parameter.max)?;
        if low == high {
            return Err("Give each claim sensitivity parameter a nonzero interval.".into());
        }
        Ok((parameter, Range { low, high }))
    })
    .collect::<Result<Vec<_>, String>>()?;
    let ranges: Vec<_> = parameters.iter().map(|(_, range)| *range).collect();
    let criteria = field(request, "criteria")?;
    let required = number(criteria, "minimum_relative_error_reduction")?;
    let residual_limit = number(criteria, "maximum_standardized_residual")?;
    let mut best = f64::INFINITY;
    let mut worst = f64::NEG_INFINITY;
    let mut passed = 0;
    let mut unscorable = 0;
    let mut results = Vec::new();
    for values in perturbations(&ranges, count, seed) {
        let rescore = |project: &Value| -> Result<Value, String> {
            let Value::Object(mut setup) = field(project, "setup")?.clone() else {
                return Err("The pinned project has no setup to perturb.".into());
            };
            let Some(Value::Object(experiment)) = setup.get_mut("experiment") else {
                return Err("The pinned project has no experiment to perturb.".into());
            };
            for ((spec, _), value) in parameters.iter().zip(&values) {
                let Some(Value::Object(section)) = experiment.get_mut(spec.section) else {
                    return Err(format!(
                        "Missing {} parameters in the pinned project.",
                        spec.section
                    ));
                };
                section.insert(spec.key.into(), (*value).into());
            }
            let project = project::create(&Value::Object(setup), packs)?;
            super::hypotheses::score(&project, suite)
        };
        let null = rescore(hypotheses[0].0)?;
        let proposed = rescore(hypotheses[1].0)?;
        let mut margin = 0.0;
        let mut scorable = true;
        let mut disconfirming = false;
        let mut numerical = 0;
        for ((observation, null), proposed) in rows(suite, "validation")
            .iter()
            .zip(rows(&null, "residuals"))
            .zip(rows(&proposed, "residuals"))
        {
            match (
                field(proposed, "observed")?,
                field(null, "predicted")?,
                field(proposed, "predicted")?,
            ) {
                (Value::Bool(observed), Value::Bool(_), Value::Bool(prediction)) => {
                    disconfirming |= observed != prediction;
                }
                (Value::Number(observed), Value::Number(baseline), Value::Number(alternative)) => {
                    let sigma = number(observation, "sigma")?;
                    let null = (baseline - observed) / sigma;
                    let alternative = (alternative - observed) / sigma;
                    margin += alternative.powi(2) - (1.0 - required) * null.powi(2);
                    disconfirming |=
                        alternative.abs() > residual_limit || alternative.abs() > null.abs();
                    numerical += 1;
                }
                _ => scorable = false,
            }
        }
        scorable &= numerical > 0 && margin.is_finite();
        if scorable {
            best = best.min(margin);
            worst = worst.max(margin);
            passed += usize::from(margin <= 0.0 && !disconfirming);
        } else {
            unscorable += 1;
        }
        results.push(Value::object([
            (
                "parameters",
                Value::object(
                    parameters
                        .iter()
                        .zip(values)
                        .map(|((spec, _), value)| (spec.key, value.into())),
                ),
            ),
            (
                "threshold_excess",
                if scorable { margin.into() } else { Value::Null },
            ),
            ("disconfirming_residual", Value::Bool(disconfirming)),
        ]));
    }
    let available = |value: f64| {
        if value.is_finite() {
            value.into()
        } else {
            Value::Null
        }
    };
    Ok(Value::object([
        ("method", "paired-sobol-joe-kuo-d6-digital-shift/v1".into()),
        ("comparison_sha256", digest(comparison).into()),
        ("scope", "Common independent uniform parameter perturbations over declared bounds. Each point reruns both hypotheses and all reserved observations.".into()),
        ("minimum_sampled_threshold_excess", available(best)),
        ("maximum_sampled_threshold_excess", available(worst)),
        ("samples_passing", (passed as f64).into()),
        ("samples_unscorable", (unscorable as f64).into()),
        ("passes_every_sample", Value::Bool(passed == count)),
        ("samples", Value::Array(results)),
    ]))
}
