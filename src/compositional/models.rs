//! Models on orthonormal log-ratio coordinates.

use super::{dot, ilr, matrix, numbers};
use crate::{
    experiment::{field, fields, list},
    json::Value,
};
use std::collections::BTreeMap;

pub(super) fn regression(request: &Value, centered: &[Vec<f64>]) -> Result<Value, String> {
    fields(
        request,
        "compositional regression",
        &["operation", "samples", "predictors"],
    )?;
    let n = centered.len();
    let rows = list(field(request, "predictors")?, "predictor rows", n, n)?;
    let len = list(&rows[0], "predictor row", 1, 16)?.len();
    if n <= len + 1 {
        return Err("Provide more samples than regression coefficients.".into());
    }
    let predictors = rows
        .iter()
        .map(|row| -> Result<Vec<f64>, String> {
            list(row, "predictors in specified order", len, len)?
                .iter()
                .map(|value| {
                    value
                        .number()
                        .filter(|x| x.abs() <= 1e12)
                        .ok_or_else(|| "Use finite bounded predictors.".into())
                })
                .collect()
        })
        .collect::<Result<Vec<Vec<_>>, _>>()?;
    let dimension = len + 1;
    let mut q = Vec::<Vec<f64>>::new();
    let mut r = vec![vec![0.0; dimension]; dimension];
    let mut scales = Vec::new();

    // Modified Gram–Schmidt with a second projection pass.
    for j in 0..dimension {
        let mut column: Vec<f64> = if j == 0 {
            vec![1.0; n]
        } else {
            predictors.iter().map(|row| row[j - 1]).collect()
        };
        let scale = dot(&column, &column).sqrt();
        if scale == 0.0 {
            return Err("Predictors must have full column rank.".into());
        }
        scales.push(scale);
        column.iter_mut().for_each(|value| *value /= scale);
        for _ in 0..2 {
            for (i, basis) in q.iter().enumerate() {
                let multiplier = dot(&column, basis);
                r[i][j] += multiplier;
                column
                    .iter_mut()
                    .zip(basis)
                    .for_each(|(value, &basis)| *value -= multiplier * basis);
            }
        }
        let diagonal = dot(&column, &column).sqrt();
        if diagonal <= 1e-11 {
            return Err("The normalized predictors are nearly collinear.".into());
        }
        r[j][j] = diagonal;
        column.iter_mut().for_each(|value| *value /= diagonal);
        q.push(column);
    }

    let responses: Vec<_> = centered.iter().map(|row| ilr(row)).collect();
    let mut estimates = Vec::new();
    let mut rmse = Vec::new();
    for axis in 0..responses[0].len() {
        let y: Vec<_> = responses.iter().map(|row| row[axis]).collect();
        let mut beta: Vec<_> = q.iter().map(|basis| dot(basis, &y)).collect();
        for i in (0..dimension).rev() {
            beta[i] = (beta[i] - dot(&r[i][i + 1..], &beta[i + 1..])) / r[i][i];
        }
        for (value, scale) in beta.iter_mut().zip(&scales) {
            *value /= scale;
        }
        let residual = predictors
            .iter()
            .zip(y)
            .map(|(x, y)| (y - beta[0] - dot(x, &beta[1..])).powi(2))
            .sum::<f64>();
        rmse.push((residual / n as f64).sqrt());
        estimates.push(beta);
    }
    Ok(Value::object([
        ("coordinates", "sequential ILR balances".into()),
        ("coefficients_by_balance", matrix(estimates)),
        ("fitted_rmse_by_balance", numbers(rmse)),
        ("samples", (n as f64).into()),
        (
            "coefficient_order",
            "intercept followed by predictors in supplied order".into(),
        ),
    ]))
}

pub(super) fn discriminate(request: &Value, centered: &[Vec<f64>]) -> Result<Value, String> {
    fields(
        request,
        "compositional discrimination",
        &["operation", "samples", "labels", "queries"],
    )?;
    let n = centered.len();
    let labels = list(field(request, "labels")?, "training labels", n, n)?
        .iter()
        .map(|value| {
            value
                .text()
                .filter(|label| !label.is_empty() && label.len() <= 128)
                .ok_or("Use nonempty class labels.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let points: Vec<_> = centered.iter().map(|row| ilr(row)).collect();
    let width = points[0].len();
    let mut groups = BTreeMap::<&str, (usize, Vec<f64>)>::new();
    for (class, coordinates) in labels.iter().zip(&points) {
        let entry = groups.entry(class).or_insert_with(|| (0, vec![0.0; width]));
        entry.0 += 1;
        entry
            .1
            .iter_mut()
            .zip(coordinates)
            .for_each(|(total, value)| *total += value);
    }
    if groups.len() < 2 || groups.len() > 128 {
        return Err("Use 2–128 reference groups.".into());
    }

    let nearest = |row: &[f64], removed: Option<&str>| {
        groups
            .iter()
            .filter_map(|(&class, (n, sums))| {
                let leave_out = removed == Some(class);
                let n = *n - usize::from(leave_out);
                if n == 0 {
                    return None;
                }
                let square = sums
                    .iter()
                    .zip(row)
                    .map(|(sum, x)| {
                        let total = if leave_out { sum - x } else { *sum };
                        (total / n as f64 - x).powi(2)
                    })
                    .sum::<f64>();
                Some((class, square))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)))
    };

    let mut valid = 0;
    let mut correct = 0;
    for (row, &actual) in points.iter().zip(&labels) {
        if groups[actual].0 < 2 {
            continue;
        }
        if let Some((predicted, _)) = nearest(row, Some(actual)) {
            valid += 1;
            correct += usize::from(predicted == actual);
        }
    }
    let queries = list(
        field(request, "queries")?,
        "unlabeled compositions",
        1,
        20_000,
    )?
    .iter()
    .map(|input| {
        let row = super::clr(&super::parts(input)?)?;
        if row.len() != width + 1 {
            return Err("Queries must use the same compositional parts as training.".into());
        }
        let (class, square) = nearest(&ilr(&row), None).ok_or("No fitted training groups.")?;
        Ok(Value::object([
            ("label", class.into()),
            ("aitchison_distance", square.sqrt().into()),
        ]))
    })
    .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::object([
        ("method", "nearest labeled centroid in ILR space".into()),
        ("predictions", Value::Array(queries)),
        ("leave_one_out_tested", (valid as f64).into()),
        (
            "leave_one_out_accuracy",
            if valid > 0 {
                (correct as f64 / valid as f64).into()
            } else {
                Value::Null
            },
        ),
    ]))
}
