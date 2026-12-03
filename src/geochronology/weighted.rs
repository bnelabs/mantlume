use super::{MAX_AGES, SUMMARY, ages, receipt};
use crate::experiment::{field, fields, label};
use crate::json::Value;
use crate::numerics::chi_square_tail;

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) * 0.5
}

pub(crate) fn weighted(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "weighted ages",
        &["measurements", "source", "filter", "outlier_method"],
    )?;
    field(request, "source")?;
    let measurements = field(request, "measurements")?;
    let rows = ages(measurements, MAX_AGES)?;
    let method = request
        .get("outlier_method")
        .map(|_| label(request, "outlier_method"))
        .transpose()?
        .unwrap_or("none");
    if !matches!(method, "none" | "iterative-2sigma" | "tukey-biweight") {
        return Err("Use none, iterative-2sigma or tukey-biweight for outlier_method.".into());
    }
    // Scale by the smallest included uncertainty so inverse weights cannot overflow.
    let minimum = rows
        .iter()
        .filter_map(|a| a.uncertainty)
        .filter(|&sigma| sigma > 0.0)
        .reduce(f64::min);
    let weights: Vec<_> = rows
        .iter()
        .map(|row| match (minimum, row.uncertainty) {
            (Some(minimum), Some(error)) if error > 0.0 => (minimum / error).powi(2),
            _ => 0.0,
        })
        .collect();
    let mut reason: Vec<_> = rows
        .iter()
        .zip(&weights)
        .map(|(row, &weight)| match row.uncertainty {
            None => Some("uncertainty-unreported"),
            Some(0.0) => Some("zero-uncertainty"),
            _ if weight == 0.0 => Some("negligible-numerical-weight"),
            _ => None,
        })
        .collect();

    let totals = |reason: &[Option<&str>]| {
        rows.iter()
            .zip(&weights)
            .zip(reason)
            .filter(|(_, reason)| reason.is_none())
            .fold((0.0, 0.0, 0), |(sum_w, sum_x, n), ((age, &w), _)| {
                (sum_w + w, sum_x + w * age.value, n + 1)
            })
    };
    let mut limit_reached = false;
    if method == "iterative-2sigma" {
        for pass in 0..64 {
            let (sum_w, sum_x, n) = totals(&reason);
            if n <= 2 {
                break;
            }
            let mut worst = None;
            let mut largest = 2.0;
            for (i, (row, &w)) in rows.iter().zip(&weights).enumerate() {
                let remainder = sum_w - w;
                let (Some(error), Some(minimum)) = (row.uncertainty, minimum) else {
                    continue;
                };
                if reason[i].is_some() || remainder <= 0.0 {
                    continue;
                }
                let center = (sum_x - w * row.value) / remainder;
                let mean_sigma = 0.5 * minimum / remainder.sqrt();
                let score = (row.value - center).abs()
                    / ((0.5 * error).powi(2) + mean_sigma.powi(2)).sqrt();
                if score > largest {
                    largest = score;
                    worst = Some(i);
                }
            }
            let Some(index) = worst else { break };
            reason[index] = Some("outside-leave-one-out-2sigma");
            limit_reached = pass == 63;
        }
    }
    if method == "tukey-biweight" {
        let mut accepted: Vec<_> = rows
            .iter()
            .zip(&reason)
            .filter_map(|(row, status)| status.is_none().then_some(row.value))
            .collect();
        if accepted.len() >= 3 {
            let center = median(&mut accepted);
            let mut deviations: Vec<_> = accepted.iter().map(|x| (x - center).abs()).collect();
            let mad = median(&mut deviations);
            if mad > 0.0 {
                for (row, reason) in rows.iter().zip(&mut reason) {
                    if reason.is_none() && (row.value - center).abs() >= 6.0 * mad {
                        *reason = Some("outside-tukey-biweight-support");
                    }
                }
            }
        }
    }

    let (sum_w, sum_x, n) = totals(&reason);
    let statistics = if n == 0 {
        Value::Null
    } else {
        let mean = sum_x / sum_w;
        let internal = minimum.unwrap_or_default() / sum_w.sqrt();
        let dof = n - 1;
        let chi_square = rows
            .iter()
            .zip(&reason)
            .filter_map(|(row, status)| {
                status
                    .is_none()
                    .then_some(row.uncertainty)
                    .flatten()
                    .map(|sigma| ((row.value - mean) / (sigma * 0.5)).powi(2))
            })
            .sum::<f64>();
        let mswd = (dof > 0).then_some(chi_square / dof as f64);
        Value::object([
            ("mean_age_ma", mean.into()),
            ("internal_2sigma_ma", internal.into()),
            ("mswd", mswd.map_or(Value::Null, Value::from)),
            (
                "chi_square_p",
                if dof > 0 {
                    chi_square_tail(chi_square, dof).into()
                } else {
                    Value::Null
                },
            ),
            (
                "expanded_2sigma_ma",
                mswd.map_or(internal, |m| internal * m.max(1.0).sqrt())
                    .into(),
            ),
            ("degrees_of_freedom", (dof as f64).into()),
        ])
    };
    let basis = list_rows(measurements);
    let decisions = basis
        .zip(reason)
        .map(|(row, reason)| {
            Ok(Value::object([
                ("id", field(row, "id")?.clone()),
                ("included", Value::Bool(reason.is_none())),
                ("exclusion_reason", reason.map_or(Value::Null, Value::from)),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(receipt(SUMMARY, request, Value::object([
        ("statistics", statistics),
        ("included_count", (n as f64).into()),
        ("outlier_method", method.into()),
        ("outlier_iteration_cap_reached", Value::Bool(limit_reached)),
        ("decisions", Value::Array(decisions)),
        ("uncertainty_basis", "Analytical 2σ. Inverse-variance weights assume independent dates.".into()),
        ("scope", "The selected age pool and its measured scatter describe a statistical comparison. Geological interpretation requires the dating system, material and specimen history.".into()),
    ])))
}

fn list_rows(value: &Value) -> impl Iterator<Item = &Value> {
    let empty = &[][..];
    match value {
        Value::Array(rows) => rows.as_slice(),
        _ => empty,
    }
    .iter()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{experiment::number, json};

    #[test]
    fn weighted_mean_retains_excluded_and_unreported_rows() {
        let request = json::parse(
            r#"{"source":"Synthetic","outlier_method":"iterative-2sigma","measurements":[
            {"id":"a","age_ma":100,"uncertainty_2sigma_ma":2},
            {"id":"b","age_ma":101,"uncertainty_2sigma_ma":2},
            {"id":"c","age_ma":140,"uncertainty_2sigma_ma":2},
            {"id":"d","age_ma":99}
        ]}"#,
        )
        .unwrap();
        let output = weighted(&request).unwrap();
        let result = output.get("result").unwrap();
        let summary = result.get("statistics").unwrap();
        assert_eq!(number(summary, "mean_age_ma").unwrap(), 100.5);
        assert_eq!(number(summary, "mswd").unwrap(), 0.5);
        assert_eq!(number(result, "included_count").unwrap(), 2.0);
        assert!(result.encode().contains("outside-leave-one-out-2sigma"));
        assert!(result.encode().contains("uncertainty-unreported"));
    }
}
