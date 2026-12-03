//! Robust screening in log-ratio space and per-analyte univariate checks.

use super::{Checks, Row, Severity, Table};
use crate::{
    compositional::{clr, covariance, ilr, pca},
    json::Value,
    numerics::{chi_square_tail, symmetric_eigen},
    uq::quantile,
};
use std::collections::BTreeSet;

fn med(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values: Vec<_> = values.into_iter().collect();
    values.sort_by(f64::total_cmp);
    quantile(&values, 0.5)
}

fn univariate(table: &Table<'_>, checks: &mut Checks) {
    for column in &table.columns {
        let mut data: Vec<_> = table
            .rows
            .iter()
            .filter_map(|row| row.observed(column.key).map(|v| (v, row.index)))
            .collect();
        if data.len() < 8 {
            continue;
        }
        let unit_count = table
            .rows
            .iter()
            .filter(|row| row.observed(column.key).is_some())
            .map(|row| row.cell(column.key).get("unit").and_then(Value::text))
            .collect::<BTreeSet<_>>()
            .len();
        if unit_count > 1 {
            continue;
        }
        data.sort_by(|a, b| a.0.total_cmp(&b.0));
        let values: Vec<_> = data.iter().map(|pair| pair.0).collect();
        let q1 = quantile(&values, 0.25);
        let q3 = quantile(&values, 0.75);
        let median = quantile(&values, 0.5);
        let mad = med(values.iter().map(|v| (v - median).abs()));
        let iqr = q3 - q1;
        let bounds = [q1 - 1.5 * iqr, q3 + 1.5 * iqr];
        for &(value, row) in &data {
            let robust_z = if mad > 0.0 {
                Some(0.674_489_75 * (value - median) / mad)
            } else {
                None
            };
            if (iqr > 0.0 && !(bounds[0]..=bounds[1]).contains(&value))
                || robust_z.is_some_and(|z| z.abs() > 3.5)
            {
                checks.add(("univariate-outlier", "outliers", Severity::Advisory), &[row],
                    Value::object([
                        ("analyte", column.key.into()), ("value", value.into()),
                        ("modified_z", robust_z.map_or(Value::Null, Value::from)),
                    ]),
                    Value::object([
                        ("iqr_fences", Value::Array(bounds.map(Value::from).to_vec())),
                        ("maximum_absolute_modified_z", 3.5.into()),
                    ]),
                    ("An observed value extends beyond an IQR fence or the modified Z-score cutoff.",
                        "Check the analytical record, units and possible geologic explanations."));
            }
        }
    }
}

fn mass(row: &Row<'_>, key: &str) -> Option<(f64, bool)> {
    let cell = row.cell(key);
    let unit_scale = match cell.get("unit")?.text()? {
        "wt%" => 0.01,
        "ppm" => 1e-6,
        _ => return None,
    };
    let half_limit = || {
        cell.get("detection_limit")?
            .number()
            .map(|limit| 0.5 * limit)
    };
    let (quantity, replace) = match cell.get("status")?.text()? {
        "observed" => {
            let amount = row.observed(key)?;
            if amount == 0.0 {
                (half_limit()?, true)
            } else {
                (amount, false)
            }
        }
        "censored_below_lod" => (half_limit()?, true),
        _ => return None,
    };
    (quantity > 0.0).then_some((unit_scale * quantity, replace))
}

fn transformed(row: &Row<'_>, columns: &[&str]) -> Option<Vec<f64>> {
    let amounts = columns
        .iter()
        .map(|column| mass(row, column))
        .collect::<Option<Vec<_>>>()?;
    let observed_total = amounts
        .iter()
        .filter(|(_, replaced)| !replaced)
        .map(|(value, _)| value)
        .sum::<f64>();
    let replacement_total = amounts
        .iter()
        .filter(|(_, replaced)| *replaced)
        .map(|(value, _)| value)
        .sum::<f64>();
    let estimated_total = observed_total + replacement_total;
    if observed_total <= 0.0 || replacement_total / estimated_total > 0.2 {
        return None;
    }
    let deweighted = 1.0 - replacement_total / estimated_total;
    let amounts: Vec<_> = amounts
        .iter()
        .map(|&(amount, replaced)| {
            if replaced {
                amount / estimated_total
            } else {
                (amount / observed_total) * deweighted
            }
        })
        .collect();
    clr(&amounts).ok()
}

fn chi_squared_quantile(dof: usize, probability: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, 250.0);
    for _ in 0..58 {
        let mid = (lo + hi) * 0.5;
        if chi_square_tail(mid, dof) > 1.0 - probability {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

fn distance(rows: &[Vec<f64>], subset: &[usize]) -> (Vec<f64>, usize) {
    let (means, covariance) = covariance(rows, subset);
    let (eigenvalues, eigenvectors) = symmetric_eigen(covariance);
    let minimum = (eigenvalues[0] * 1e-12).max(1e-14);
    let rank = eigenvalues
        .iter()
        .take_while(|&eigenvalue| *eigenvalue > minimum)
        .count();
    let squared = rows
        .iter()
        .map(|row| {
            (0..rank)
                .map(|axis| {
                    let projected = row
                        .iter()
                        .zip(&means)
                        .zip(&eigenvectors)
                        .map(|((&x, &mean), vector)| (x - mean) * vector[axis])
                        .sum::<f64>();
                    projected * projected / eigenvalues[axis]
                })
                .sum()
        })
        .collect();
    (squared, rank)
}

fn robust_distances(rows: &[Vec<f64>]) -> (Vec<f64>, usize) {
    let n = rows.len();
    let p = rows[0].len();
    let centers: Vec<_> = (0..p)
        .map(|index| med(rows.iter().map(|row| row[index])))
        .collect();
    let scales: Vec<_> = (0..p)
        .map(|index| {
            (1.4826 * med(rows.iter().map(|row| (row[index] - centers[index]).abs()))).max(1e-8)
        })
        .collect();
    let robust_rank = rows
        .iter()
        .map(|row| {
            row.iter()
                .zip(&centers)
                .zip(&scales)
                .map(|((&value, &center), &scale)| ((value - center) / scale).powi(2))
                .sum::<f64>()
        })
        .collect::<Vec<_>>();
    let mut subset: Vec<_> = (0..n).collect();
    subset.sort_by(|&i, &j| robust_rank[i].total_cmp(&robust_rank[j]));
    let retained = (n * 3 / 4).max(p + 2);
    let mut squared = robust_rank;
    let mut rank = 0;
    for _ in 0..4 {
        (squared, rank) = distance(rows, &subset[..retained]);
        subset.sort_by(|&i, &j| squared[i].total_cmp(&squared[j]));
    }
    if rank > 0 {
        let center = med(squared.iter().copied());
        let expected = chi_squared_quantile(rank, 0.5);
        if center > 0.0 {
            for value in &mut squared {
                *value *= expected / center;
            }
        }
    }
    (squared, rank)
}

pub(super) fn screen(table: &Table<'_>, checks: &mut Checks) -> Value {
    univariate(table, checks);
    let mut seen = BTreeSet::new();
    let columns: Vec<_> = table
        .columns
        .iter()
        .filter(|column| {
            matches!(column.role, Some("oxide" | "element"))
                && !matches!(
                    column.analyte,
                    Some("LOI" | "H2O" | "H2O+" | "CO2" | "FeOT" | "Fe2O3T")
                )
                && table
                    .rows
                    .iter()
                    .filter(|row| mass(row, column.key).is_some())
                    .count()
                    * 10
                    >= table.rows.len() * 9
                && seen.insert(column.analyte.unwrap_or(column.key))
        })
        .take(12)
        .map(|column| column.key)
        .collect();
    if columns.len() < 3 {
        return Value::object([("status", "fewer than three comparable parts".into())]);
    }
    let (names, centered): (Vec<_>, Vec<_>) = table
        .rows
        .iter()
        .filter_map(|row| transformed(row, &columns).map(|parts| (row, parts)))
        .unzip();
    if centered.len() < (3 * columns.len()).max(12) {
        return Value::object([(
            "status",
            "too few complete compositions for robust covariance".into(),
        )]);
    }

    let balances: Vec<_> = centered.iter().map(|row| ilr(row)).collect();
    let (squared, dof) = robust_distances(&balances);
    if dof == 0 {
        return Value::object([("status", "composition covariance has zero rank".into())]);
    }
    let cutoff = chi_squared_quantile(dof, 0.975);
    let (scores, eigenvalues, vectors) = pca(&centered);
    let scores = names.iter().zip(scores).zip(&squared).map(|((row, values), &distance)| {
        let outlier = distance > cutoff;
        if outlier {
            checks.add(("compositional-outlier", "outliers", Severity::Warning), &[row.index],
                distance.into(), cutoff.into(), ("The robust ILR Mahalanobis distance exceeds the χ² screening cutoff.",
                    "Compare the row with its raw assay, provenance and the fitted compositional cohort."));
        }
        Value::object([
            ("sample_id", row.sample.into()), ("source_row", (row.index as f64).into()),
            ("pc1", values[0].into()), ("pc2", values[1].into()), ("mahalanobis_squared", distance.into()),
            ("outlier", Value::Bool(outlier)),
        ])
    }).collect();
    let loadings = columns
        .iter()
        .zip(vectors)
        .map(|(&name, vector)| {
            Value::object([
                ("analyte", name.into()),
                ("pc1", (vector[0] * eigenvalues[0].max(0.0).sqrt()).into()),
                ("pc2", (vector[1] * eigenvalues[1].max(0.0).sqrt()).into()),
            ])
        })
        .collect();
    let mut order: Vec<_> = (0..squared.len()).collect();
    order.sort_by(|&a, &b| squared[a].total_cmp(&squared[b]));
    let qq = order
        .iter()
        .enumerate()
        .map(|(rank, &index)| {
            Value::object([
                (
                    "expected",
                    chi_squared_quantile(dof, (rank as f64 + 0.5) / order.len() as f64).into(),
                ),
                ("observed", squared[index].into()),
                ("sample_id", names[index].sample.into()),
                ("outlier", Value::Bool(squared[index] > cutoff)),
            ])
        })
        .collect();
    Value::object([
        ("status", "evaluated".into()),
        ("comparable_rows", (centered.len() as f64).into()),
        ("degrees_of_freedom", (dof as f64).into()),
        ("chi_squared_cutoff", cutoff.into()),
        ("scores", Value::Array(scores)),
        ("loadings", Value::Array(loadings)),
        ("qq", Value::Array(qq)),
    ])
}
