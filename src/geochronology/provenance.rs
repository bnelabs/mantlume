use super::{Age, COMPARE, ages, bounded, receipt, unsigned};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::numerics::{exp, ln};
use crate::timescale;
use std::collections::BTreeSet;
use std::f64::consts::PI;

struct Sample<'a> {
    name: &'a str,
    ages: Vec<Age>,
    bandwidth: f64,
}

fn quantile(ages: &[Age], fraction: f64) -> f64 {
    let index = fraction * (ages.len() - 1) as f64;
    let lower = index as usize;
    let upper = index.ceil() as usize;
    ages[lower].value + (index - lower as f64) * (ages[upper].value - ages[lower].value)
}

fn bandwidth(ages: &[Age]) -> f64 {
    let n = ages.len() as f64;
    let mean = ages.iter().map(|row| row.value).sum::<f64>() / n;
    let sd = (ages
        .iter()
        .map(|row| (row.value - mean).powi(2))
        .sum::<f64>()
        / (n - 1.0).max(1.0))
    .sqrt();
    let iqr = (quantile(ages, 0.75) - quantile(ages, 0.25)) / 1.348_979_500_392_163_4;
    let spread = if iqr > 0.0 { sd.min(iqr) } else { sd };
    if spread > 0.0 {
        (0.9 * spread * exp(-0.2 * ln(n))).max(0.01)
    } else {
        ages.iter()
            .filter_map(|age| age.uncertainty)
            .filter(|&sigma| sigma > 0.0)
            .reduce(f64::min)
            .map_or(0.5, |error| (0.5 * error).max(0.01))
    }
}

fn gaussian(delta: f64, sigma: f64) -> f64 {
    let z = delta / sigma;
    if z.abs() > 12.0 {
        0.0
    } else {
        exp(-0.5 * z * z) / (sigma * 2.506_628_274_631_000_2)
    }
}

fn adaptive_widths(ages: &[Age], base: f64) -> Vec<f64> {
    let radius = 12.0 * base;
    let n = ages.len() as f64;
    let pilot: Vec<_> = ages
        .iter()
        .map(|target| {
            let lo = ages.partition_point(|age| age.value < target.value - radius);
            let hi = ages.partition_point(|age| age.value <= target.value + radius);
            ages[lo..hi]
                .iter()
                .map(|age| gaussian(target.value - age.value, base))
                .sum::<f64>()
                / n
        })
        .collect();
    let geometric_mean = pilot.iter().map(|&y| ln(y)).sum::<f64>() / n;
    pilot
        .into_iter()
        .map(|p| base * exp(0.5 * (geometric_mean - ln(p))).clamp(1.0 / 3.0, 3.0))
        .collect()
}

struct Density {
    kde: Vec<f64>,
    pdp: Option<Vec<f64>>,
    pdp_count: usize,
}

fn densities(sample: &Sample<'_>, grid: &[f64]) -> Density {
    let widths = adaptive_widths(&sample.ages, sample.bandwidth);
    let kde = grid
        .iter()
        .map(|&x| {
            sample
                .ages
                .iter()
                .zip(&widths)
                .map(|(age, &sigma)| gaussian(x - age.value, sigma))
                .sum::<f64>()
                / widths.len() as f64
        })
        .collect();
    let pdp_ages: Vec<_> = sample
        .ages
        .iter()
        .filter_map(|age| {
            age.uncertainty
                .filter(|&sigma| sigma > 0.0)
                .map(|sigma| (age.value, (sigma * 0.5).max(1e-12)))
        })
        .collect();
    let pdp = (!pdp_ages.is_empty()).then(|| {
        grid.iter()
            .map(|&x| {
                pdp_ages
                    .iter()
                    .map(|&(age, sigma)| gaussian(x - age, sigma))
                    .sum::<f64>()
                    / pdp_ages.len() as f64
            })
            .collect()
    });
    Density {
        kde,
        pdp,
        pdp_count: pdp_ages.len(),
    }
}

fn ecdf_metrics(a: &[Age], b: &[Age]) -> (f64, f64, f64) {
    let (mut i, mut j) = (0, 0);
    let mut high = 0.0_f64;
    let mut low = 0.0_f64;
    let mut area = 0.0;
    let mut previous = a[0].value.min(b[0].value);
    while i < a.len() || j < b.len() {
        let x = a
            .get(i)
            .map_or(f64::INFINITY, |a| a.value)
            .min(b.get(j).map_or(f64::INFINITY, |b| b.value));
        let delta = i as f64 / a.len() as f64 - j as f64 / b.len() as f64;
        area += (x - previous) * delta.abs();
        while i < a.len() && a[i].value == x {
            i += 1;
        }
        while j < b.len() && b[j].value == x {
            j += 1;
        }
        let delta = i as f64 / a.len() as f64 - j as f64 / b.len() as f64;
        high = high.max(delta);
        low = low.min(delta);
        previous = x;
    }
    (high.max(-low), high - low, area)
}

fn ks_tail(d: f64, n: usize, m: usize) -> f64 {
    if d == 0.0 {
        return 1.0;
    }
    let radius = ((n as f64 * m as f64) / (n + m) as f64).sqrt();
    let scaled = (radius + 0.12 + 0.11 / radius) * d;
    if scaled < 1.0 {
        // Jacobi-transformed series avoids cancellation when D is near zero.
        let series = (1..=12)
            .map(|i| exp(-((2 * i - 1) as f64 * PI / scaled).powi(2) / 8.0))
            .sum::<f64>();
        (1.0 - (2.0 * PI).sqrt() * series / scaled).clamp(0.0, 1.0)
    } else {
        let series = (1..=32)
            .map(|i| {
                let sign = if i % 2 == 0 { -1.0 } else { 1.0 };
                sign * exp(-2.0 * (f64::from(i) * scaled).powi(2))
            })
            .sum::<f64>();
        (2.0 * series).clamp(0.0, 1.0)
    }
}

fn trapz(y: &[f64], dx: f64) -> f64 {
    dx * (y.iter().sum::<f64>() - 0.5 * (y[0] + y[y.len() - 1]))
}

fn density_metrics(x: &[f64], y: &[f64], dx: f64) -> (Value, Value, Value) {
    let (area_x, area_y) = (trapz(x, dx), trapz(y, dx));
    if area_x <= 0.0 || area_y <= 0.0 {
        return (Value::Null, Value::Null, Value::Null);
    }
    let (mx, my) = (
        x.iter().sum::<f64>() / x.len() as f64,
        y.iter().sum::<f64>() / y.len() as f64,
    );
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    let (mut overlap, mut bc) = (0.0, 0.0);
    let length = x.len();
    for (i, (&x, &y)) in x.iter().zip(y).enumerate() {
        let weight = if i == 0 || i + 1 == length { 0.5 } else { 1.0 };
        xy += (x - mx) * (y - my);
        xx += (x - mx).powi(2);
        yy += (y - my).powi(2);
        let (p, q) = (x / area_x, y / area_y);
        overlap += weight * p.min(q);
        bc += weight * (p * q).sqrt();
    }
    let r_squared = if xx * yy > 0.0 {
        (xy * xy / (xx * yy)).clamp(0.0, 1.0).into()
    } else {
        Value::Null
    };
    (
        r_squared,
        (dx * overlap).clamp(0.0, 1.0).into(),
        (dx * bc).clamp(0.0, 1.0).into(),
    )
}

fn mds(distance: &[Vec<f64>]) -> (Vec<[f64; 2]>, [f64; 2]) {
    let n = distance.len();
    let means: Vec<_> = distance
        .iter()
        .map(|row| row.iter().map(|d| d * d).sum::<f64>() / n as f64)
        .collect();
    let grand = means.iter().sum::<f64>() / n as f64;
    let mut matrix: Vec<_> = distance
        .iter()
        .enumerate()
        .map(|(i, row)| {
            row.iter()
                .enumerate()
                .map(|(j, d)| -0.5 * (d * d - means[i] - means[j] + grand))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut eigenvectors: Vec<_> = (0..n)
        .map(|i| (0..n).map(|j| f64::from(i == j)).collect::<Vec<_>>())
        .collect();
    let scale = matrix
        .iter()
        .enumerate()
        .map(|(i, row)| row[i].abs())
        .fold(0.0, f64::max);
    for _ in 0..(32 * n * n) {
        let mut largest = 0.0;
        let (mut i, mut j) = (0, 1);
        for (a, row) in matrix.iter().enumerate() {
            for (b, &value) in row.iter().enumerate().skip(a + 1) {
                if value.abs() > largest {
                    (largest, i, j) = (value.abs(), a, b);
                }
            }
        }
        if largest <= 1e-14 * scale.max(1.0) {
            break;
        }
        let offdiag = matrix[i][j];
        let tau = (matrix[j][j] - matrix[i][i]) / (2.0 * offdiag);
        let tangent = 1.0_f64.copysign(tau) / (tau.abs() + (1.0 + tau * tau).sqrt());
        let cosine = 1.0 / (1.0 + tangent * tangent).sqrt();
        let sine = tangent * cosine;
        matrix[i][i] -= tangent * offdiag;
        matrix[j][j] += tangent * offdiag;
        matrix[i][j] = 0.0;
        matrix[j][i] = 0.0;
        for k in 0..n {
            if k != i && k != j {
                let (a, b) = (matrix[k][i], matrix[k][j]);
                matrix[k][i] = cosine * a - sine * b;
                matrix[k][j] = sine * a + cosine * b;
                matrix[i][k] = matrix[k][i];
                matrix[j][k] = matrix[k][j];
            }
            let (a, b) = (eigenvectors[k][i], eigenvectors[k][j]);
            eigenvectors[k][i] = cosine * a - sine * b;
            eigenvectors[k][j] = sine * a + cosine * b;
        }
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by(|&i, &j| matrix[j][j].total_cmp(&matrix[i][i]));
    let values = [matrix[order[0]][order[0]], matrix[order[1]][order[1]]];
    let coordinates = eigenvectors
        .into_iter()
        .map(|row| std::array::from_fn(|axis| row[order[axis]] * values[axis].max(0.0).sqrt()))
        .collect();
    (coordinates, values)
}

pub(crate) fn compare(request: &Value) -> Result<Value, String> {
    fields(request, "provenance comparison", &["samples", "age_grid"])?;
    let mut names = BTreeSet::new();
    let samples = list(field(request, "samples")?, "provenance samples", 2, 24)?
        .iter()
        .map(|sample| {
            fields(
                sample,
                "provenance sample",
                &["id", "source", "measurements"],
            )?;
            field(sample, "source")?;
            let name = label(sample, "id")?;
            if !names.insert(name) {
                return Err(format!("Duplicate sample name {name}."));
            }
            let mut ages = ages(field(sample, "measurements")?, 8_000)?;
            ages.sort_by(|a, b| a.value.total_cmp(&b.value));
            Ok(Sample {
                name,
                bandwidth: bandwidth(&ages),
                ages,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if samples.iter().map(|s| s.ages.len()).sum::<usize>() > 25_000 {
        return Err("Limit provenance comparisons to 25,000 measurements in total.".into());
    }
    let chart = timescale::chart();
    let (mut lower, mut upper) = (chart.oldest_ma, 0.0_f64);
    for sample in &samples {
        let buffer = 6.0 * sample.bandwidth;
        lower = lower.min((sample.ages[0].value - buffer).max(0.0));
        upper = upper.max((sample.ages[sample.ages.len() - 1].value + buffer).min(chart.oldest_ma));
    }
    let count = if let Some(grid) = request.get("age_grid") {
        fields(grid, "age grid", &["minimum_ma", "maximum_ma", "nodes"])?;
        lower = bounded(grid, "minimum_ma", 0.0, chart.oldest_ma)?;
        upper = bounded(grid, "maximum_ma", lower, chart.oldest_ma)?;
        unsigned(grid, "nodes", 16, 4096)?
    } else {
        512
    };
    let dx = (upper - lower) / (count - 1) as f64;
    if dx < 1e-9 {
        return Err("Choose a nonzero grid interval with at least 1e-9 Ma spacing.".into());
    }
    let grid: Vec<_> = (0..count).map(|i| lower + dx * i as f64).collect();
    let density: Vec<_> = samples
        .iter()
        .map(|sample| densities(sample, &grid))
        .collect();
    let mut distances = vec![vec![0.0; samples.len()]; samples.len()];
    let mut pairs = Vec::new();
    for (i, a) in samples.iter().enumerate() {
        for (j, b) in samples.iter().enumerate().skip(i + 1) {
            let (d, kuiper, w) = ecdf_metrics(&a.ages, &b.ages);
            let (r2, likeness, similarity) = density_metrics(&density[i].kde, &density[j].kde, dx);
            distances[i][j] = w;
            distances[j][i] = w;
            pairs.push(Value::object([
                ("a", a.name.into()),
                ("b", b.name.into()),
                ("ks_d", d.into()),
                (
                    "ks_asymptotic_p",
                    ks_tail(d, a.ages.len(), b.ages.len()).into(),
                ),
                ("kuiper_v", kuiper.into()),
                ("wasserstein_1_ma", w.into()),
                ("zero_lag_pearson_r_squared", r2),
                ("likeness", likeness),
                ("similarity", similarity),
            ]));
        }
    }
    let (positions, eigenvalues) = mds(&distances);
    let series = samples
        .iter()
        .zip(density)
        .zip(positions)
        .map(|((sample, density), position)| {
            let array =
                |values: Vec<f64>| Value::Array(values.into_iter().map(Value::from).collect());
            Value::object([
                ("id", sample.name.into()),
                ("count", (sample.ages.len() as f64).into()),
                ("bandwidth_pilot_ma", sample.bandwidth.into()),
                ("kde_per_ma", array(density.kde)),
                ("pdp_per_ma", density.pdp.map_or(Value::Null, array)),
                ("pdp_count", (density.pdp_count as f64).into()),
                ("mds_ma", array(position.to_vec())),
            ])
        })
        .collect();
    let timescale = chart.report(None)?;
    let units = list(field(&timescale, "units")?, "timescale units", 1, 500)?
        .iter()
        .filter(|unit| {
            matches!(
                unit.get("rank").and_then(Value::text),
                Some("Period" | "Epoch")
            ) && unit
                .get("younger")
                .and_then(|v| v.get("age_ma"))
                .and_then(Value::number)
                .is_some_and(|y| y <= upper)
                && unit
                    .get("older")
                    .and_then(|v| v.get("age_ma"))
                    .and_then(Value::number)
                    .is_some_and(|o| o >= lower)
        })
        .cloned()
        .collect();
    Ok(receipt(COMPARE, request, Value::object([
        ("grid_age_ma", Value::Array(grid.into_iter().map(Value::from).collect())),
        ("timescale_source", field(&timescale, "source")?.clone()),
        ("timescale_intervals", Value::Array(units)),
        ("samples", Value::Array(series)),
        ("pairs", Value::Array(pairs)),
        ("mds_eigenvalues_ma_squared", Value::Array(eigenvalues.into_iter().map(Value::from).collect())),
        ("method_notes", "Abramson square-root adaptive Gaussian KDE with Silverman pilot. PDP uses individual reported 1σ kernel widths. KS p uses the continuous-null asymptotic approximation. Density overlap and Bhattacharyya similarity are normalized over the plotted age grid. MDS embeds the empirical Wasserstein distances.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_ages_and_constant_shifts_obey_ecdf_invariants() {
        let a = [1., 3., 3., 8.].map(|value| Age {
            value,
            uncertainty: Some(0.2),
        });
        let b = a.map(|mut age| {
            age.value += 2.0;
            age
        });
        assert_eq!(ecdf_metrics(&a, &a), (0.0, 0.0, 0.0));
        assert_eq!(ecdf_metrics(&a, &b).2, 2.0);
        assert_eq!(ks_tail(0.0, 4, 4), 1.0);
        assert_eq!(
            density_metrics(&[0.1, 0.8, 0.1], &[0.1, 0.8, 0.1], 0.5).1,
            1.0.into()
        );
        let (coordinates, _) = mds(&[vec![0.0, 2.0], vec![2.0, 0.0]]);
        assert!(((coordinates[0][0] - coordinates[1][0]).abs() - 2.0).abs() < 1e-12);
    }
}
