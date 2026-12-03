//! Aitchison statistics on strictly positive compositional parts.

mod models;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::symmetric_eigen,
    research::receipt,
};

pub(crate) const FORMAT: &str = "compositional-aitchison/v1";

pub(crate) fn clr(parts: &[f64]) -> Result<Vec<f64>, String> {
    if !(2..=32).contains(&parts.len())
        || parts.iter().any(|&part| !part.is_finite() || part <= 0.0)
    {
        return Err("Supply 2–32 finite positive compositional parts.".into());
    }
    let logs: Vec<_> = parts.iter().map(|part| part.ln()).collect();
    let mean = logs.iter().sum::<f64>() / logs.len() as f64;
    Ok(logs.into_iter().map(|value| value - mean).collect())
}

pub(crate) fn ilr(centered: &[f64]) -> Vec<f64> {
    (1..centered.len())
        .map(|index| {
            let n = index as f64;
            (n / (n + 1.0)).sqrt() * (centered[..index].iter().sum::<f64>() / n - centered[index])
        })
        .collect()
}

fn close(logs: &[f64]) -> Result<Vec<f64>, String> {
    let shift = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let values: Vec<_> = logs.iter().map(|log| (log - shift).exp()).collect();
    let total = values.iter().sum::<f64>();
    let closed: Vec<_> = values.into_iter().map(|value| value / total).collect();
    if closed
        .iter()
        .any(|value| *value <= 0.0 || !value.is_finite())
    {
        return Err("The closed composition exceeds the numeric range for positive parts.".into());
    }
    Ok(closed)
}

pub(crate) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

pub(crate) fn covariance(rows: &[Vec<f64>], indices: &[usize]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let dimension = rows[0].len();
    let n = indices.len() as f64;
    let mut means = vec![0.0; dimension];
    for &index in indices {
        for (mean, value) in means.iter_mut().zip(&rows[index]) {
            *mean += value / n;
        }
    }
    let mut covariance = vec![vec![0.0; dimension]; dimension];
    for &index in indices {
        let row = &rows[index];
        for i in 0..dimension {
            for j in 0..=i {
                covariance[i][j] += (row[i] - means[i]) * (row[j] - means[j]) / (n - 1.0);
            }
        }
    }
    for i in 1..dimension {
        let (earlier, rest) = covariance.split_at_mut(i);
        for (j, row) in earlier.iter_mut().enumerate() {
            row[i] = rest[0][j];
        }
    }
    (means, covariance)
}

pub(crate) fn pca(rows: &[Vec<f64>]) -> (Vec<Vec<f64>>, Vec<f64>, Vec<Vec<f64>>) {
    let indices: Vec<_> = (0..rows.len()).collect();
    let (means, cov) = covariance(rows, &indices);
    let (values, vectors) = symmetric_eigen(cov);
    let transformed = rows
        .iter()
        .map(|row| {
            (0..means.len())
                .map(|axis| {
                    row.iter()
                        .zip(&means)
                        .zip(&vectors)
                        .map(|((&value, &mean), vector)| (value - mean) * vector[axis])
                        .sum()
                })
                .collect()
        })
        .collect();
    (transformed, values, vectors)
}

fn parts(input: &Value) -> Result<Vec<f64>, String> {
    let parts = list(input, "composition", 2, 32)?
        .iter()
        .map(|part| part.number().ok_or("Compositional parts must be numbers."))
        .collect::<Result<Vec<_>, _>>()?;
    clr(&parts)?;
    Ok(parts)
}

fn numbers(values: Vec<f64>) -> Value {
    Value::Array(values.into_iter().map(Value::from).collect())
}

fn matrix(values: Vec<Vec<f64>>) -> Value {
    Value::Array(values.into_iter().map(numbers).collect())
}

fn balances(centered: &[f64], partitions: &Value) -> Result<Vec<f64>, String> {
    let size = centered.len();
    let rows = list(
        partitions,
        "sequential binary partition",
        size - 1,
        size - 1,
    )?;
    let mut basis = Vec::<Vec<f64>>::new();
    for row in rows {
        fields(row, "balance split", &["positive", "negative"])?;
        let mut axes = vec![0.0; size];
        let positive = list(field(row, "positive")?, "positive parts", 1, size - 1)?;
        let negative = list(field(row, "negative")?, "negative parts", 1, size - 1)?;
        let (a, b) = (positive.len() as f64, negative.len() as f64);
        for (indices, weight) in [
            (positive, (b / (a * (a + b))).sqrt()),
            (negative, -(a / (b * (a + b))).sqrt()),
        ] {
            for index in indices {
                let index = index
                    .u64()
                    .filter(|&index| (1..=size as u64).contains(&index))
                    .ok_or("Balance part indices are one-based.")?
                    as usize
                    - 1;
                if axes[index] != 0.0 {
                    return Err("A part occurs twice in a balance.".into());
                }
                axes[index] = weight;
            }
        }
        if basis
            .iter()
            .any(|previous| dot(&axes, previous).abs() > 1e-12)
        {
            return Err("The listed balance splits do not form an orthonormal partition.".into());
        }
        basis.push(axes);
    }
    Ok(basis.iter().map(|row| dot(row, centered)).collect())
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    let operation = label(request, "operation")?;
    let result = match operation {
        "transforms" => {
            fields(
                request,
                "compositional transforms",
                &[
                    "operation",
                    "parts",
                    "other",
                    "power",
                    "partition",
                    "reference_part",
                ],
            )?;
            let parts = parts(field(request, "parts")?)?;
            let centered = clr(&parts)?;
            let reference = request
                .get("reference_part")
                .map(|_| {
                    crate::research::count(request, "reference_part", 1, parts.len()).map(|i| i - 1)
                })
                .transpose()?
                .unwrap_or(parts.len() - 1);
            let alr = centered
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != reference)
                .map(|(_, value)| value - centered[reference])
                .collect();
            let ilr = if let Some(partition) = request.get("partition") {
                balances(&centered, partition)?
            } else {
                ilr(&centered)
            };
            let mut output = vec![
                ("closure", numbers(close(&centered)?)),
                ("clr", numbers(centered.clone())),
                ("alr", numbers(alr)),
                ("ilr", numbers(ilr)),
                ("reference_part", ((reference + 1) as f64).into()),
            ];
            if let Some(other) = request.get("other") {
                let right = clr(&self::parts(other)?)?;
                if right.len() != centered.len() {
                    return Err("Compositions require the same part order.".into());
                }
                let sum: Vec<_> = centered.iter().zip(&right).map(|(a, b)| a + b).collect();
                let difference: Vec<_> = centered.iter().zip(&right).map(|(a, b)| a - b).collect();
                output.extend([
                    ("perturbation", numbers(close(&sum)?)),
                    ("aitchison_inner_product", dot(&centered, &right).into()),
                    (
                        "aitchison_distance",
                        dot(&difference, &difference).sqrt().into(),
                    ),
                ]);
            }
            if request.get("power").is_some() {
                let power = crate::research::bounded(request, "power", -100.0, 100.0)?;
                let scaled: Vec<_> = centered.iter().map(|value| value * power).collect();
                output.push(("powering", numbers(close(&scaled)?)));
            }
            Value::object(output)
        }
        "pca" => {
            fields(request, "compositional PCA", &["operation", "samples"])?;
            let rows = read_samples(request, 2)?;
            let (scores, eigenvalues, vectors) = pca(&rows);
            Value::object([
                ("coordinates", "centered log-ratio".into()),
                ("scores", matrix(scores)),
                (
                    "eigenvalues",
                    numbers(
                        eigenvalues
                            .into_iter()
                            .map(|value| value.max(0.0))
                            .collect(),
                    ),
                ),
                ("eigenvectors_by_column", matrix(vectors)),
            ])
        }
        "regression" => models::regression(request, &read_samples(request, 3)?)?,
        "discriminate" => models::discriminate(request, &read_samples(request, 2)?)?,
        _ => return Err("Choose transforms, pca, regression or discriminate.".into()),
    };
    Ok(receipt(FORMAT, request, result))
}

fn read_samples(request: &Value, minimum: usize) -> Result<Vec<Vec<f64>>, String> {
    let rows = list(field(request, "samples")?, "compositions", minimum, 20_000)?
        .iter()
        .map(|input| clr(&parts(input)?))
        .collect::<Result<Vec<_>, _>>()?;
    if rows.iter().any(|row| row.len() != rows[0].len()) {
        return Err("All compositions must have the same part order.".into());
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ilr_is_an_aitchison_isometry() {
        let a = clr(&[0.02, 0.38, 0.60, 0.45]).unwrap();
        let b = clr(&[5.0, 0.2, 12.0, 3.0]).unwrap();
        let euclidean = |a: &[f64], b: &[f64]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        assert!((euclidean(&a, &b) - euclidean(&ilr(&a), &ilr(&b))).abs() < 1e-12);
    }
}
