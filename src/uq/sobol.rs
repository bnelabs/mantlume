use super::{Range, SplitMix64, quantile};
use crate::json::Value;

// Dimensions 2–32 from Joe and Kuo's D(6) table, new-joe-kuo-6.21201.
// https://web.maths.unsw.edu.au/~fkuo/sobol/
const POLYNOMIALS: [(u32, &[u32]); 31] = [
    (0, &[1]),
    (1, &[1, 3]),
    (1, &[1, 3, 1]),
    (2, &[1, 1, 1]),
    (1, &[1, 1, 3, 3]),
    (4, &[1, 3, 5, 13]),
    (2, &[1, 1, 5, 5, 17]),
    (4, &[1, 1, 5, 5, 5]),
    (7, &[1, 1, 7, 11, 19]),
    (11, &[1, 1, 5, 1, 1]),
    (13, &[1, 1, 1, 3, 11]),
    (14, &[1, 3, 5, 5, 31]),
    (1, &[1, 3, 3, 9, 7, 49]),
    (13, &[1, 1, 1, 15, 21, 21]),
    (16, &[1, 3, 1, 13, 27, 49]),
    (19, &[1, 1, 1, 15, 7, 5]),
    (22, &[1, 3, 1, 15, 13, 25]),
    (25, &[1, 1, 5, 5, 19, 61]),
    (1, &[1, 3, 7, 11, 23, 15, 103]),
    (4, &[1, 3, 7, 13, 13, 15, 69]),
    (7, &[1, 1, 3, 13, 7, 35, 63]),
    (8, &[1, 3, 5, 9, 1, 25, 53]),
    (14, &[1, 3, 1, 13, 9, 35, 107]),
    (19, &[1, 3, 1, 5, 27, 61, 31]),
    (21, &[1, 1, 5, 11, 19, 41, 61]),
    (28, &[1, 3, 5, 3, 3, 13, 69]),
    (31, &[1, 1, 7, 13, 1, 19, 1]),
    (32, &[1, 3, 7, 5, 13, 19, 59]),
    (37, &[1, 1, 3, 9, 25, 29, 41]),
    (41, &[1, 3, 5, 13, 23, 1, 55]),
    (42, &[1, 3, 7, 3, 13, 59, 17]),
];

fn directions(dimension: usize) -> [u32; 32] {
    if dimension == 0 {
        return std::array::from_fn(|i| 1 << (31 - i));
    }
    let (mask, initial) = POLYNOMIALS[dimension - 1];
    let degree = initial.len();
    let mut row = [0; 32];
    for (i, &value) in initial.iter().enumerate() {
        row[i] = value << (31 - i);
    }
    for i in degree..32 {
        let mut value = row[i - degree] ^ (row[i - degree] >> degree);
        for j in 1..degree {
            if mask & (1 << (degree - 1 - j)) != 0 {
                value ^= row[i - j];
            }
        }
        row[i] = value;
    }
    row
}

pub(crate) fn perturbations(
    ranges: &[Range],
    size: usize,
    seed: u64,
) -> impl Iterator<Item = Vec<f64>> + '_ {
    let mut random = SplitMix64(seed);
    let mut bits: Vec<_> = ranges.iter().map(|_| random.next() as u32).collect();
    let rows: Vec<_> = (0..ranges.len()).map(directions).collect();
    (0..size).map(move |index| {
        if index != 0 {
            let column = index.trailing_zeros() as usize;
            for (value, direction) in bits.iter_mut().zip(&rows) {
                *value ^= direction[column];
            }
        }
        ranges
            .iter()
            .zip(&bits)
            .map(|(range, value)| range.interpolate((f64::from(*value) + 0.5) / 4_294_967_296.0))
            .collect()
    })
}

pub(super) fn evaluate(
    ranges: &[Range],
    size: usize,
    bootstraps: usize,
    replicate_seed: u64,
    model: impl Fn(&[f64]) -> Result<f64, String>,
) -> Result<Value, String> {
    let dims = ranges.len();
    let rows: Vec<_> = (0..2 * dims).map(directions).collect();
    let mut prng = SplitMix64(replicate_seed);
    let mut sequence: Vec<_> = (0..2 * dims).map(|_| prng.next() as u32).collect();
    let mut bases = Vec::with_capacity(size);
    let mut crosses = vec![Vec::with_capacity(size); dims];
    let mut a = vec![0.0; dims];
    let mut b = a.clone();
    let check = |x: &[f64]| {
        model(x).and_then(|value| {
            value
                .is_finite()
                .then_some(value)
                .ok_or_else(|| "The forward model returned a nonfinite value.".into())
        })
    };
    for i in 0..size {
        if i != 0 {
            let column = i.trailing_zeros() as usize;
            for (value, row) in sequence.iter_mut().zip(&rows) {
                *value ^= row[column];
            }
        }
        for (j, &range) in ranges.iter().enumerate() {
            let unit = |bits: u32| (f64::from(bits) + 0.5) / 4_294_967_296.0;
            a[j] = range.interpolate(unit(sequence[j]));
            b[j] = range.interpolate(unit(sequence[dims + j]));
        }
        let (fa, fb) = (check(&a)?, check(&b)?);
        bases.push([fa, fb]);
        for (j, mixed) in crosses.iter_mut().enumerate() {
            let previous = a[j];
            a[j] = b[j];
            mixed.push(check(&a)?);
            a[j] = previous;
        }
    }
    let moments = |indices: &[usize]| {
        let mean = indices
            .iter()
            .map(|&i| bases[i][0] + bases[i][1])
            .sum::<f64>()
            / (2 * indices.len()) as f64;
        let variance = indices
            .iter()
            .map(|&i| (bases[i][0] - mean).powi(2) + (bases[i][1] - mean).powi(2))
            .sum::<f64>()
            / (2 * indices.len()) as f64;
        (mean, variance)
    };
    let metrics = |indices: &[usize], mean: f64, variance: f64, mixed: &[f64]| {
        let (first, total) = indices.iter().fold((0.0, 0.0), |(first, total), &i| {
            let [a, b] = bases[i];
            let delta = mixed[i] - a;
            (first + (b - mean) * delta, total + 0.5 * delta * delta)
        });
        let scale = variance * indices.len() as f64;
        [first / scale, total / scale]
    };
    let mut indices: Vec<_> = (0..size).collect();
    let (mean, variance) = moments(&indices);
    if variance <= 0.0 || !variance.is_finite() {
        return Err("Sobol indices require finite, nonzero output variance.".into());
    }
    let estimates: Vec<_> = crosses
        .iter()
        .map(|mixed| metrics(&indices, mean, variance, mixed))
        .collect();
    let mut samples: Vec<[Vec<f64>; 2]> =
        vec![std::array::from_fn(|_| Vec::with_capacity(bootstraps)); dims];
    for _ in 0..bootstraps {
        for i in &mut indices {
            *i = (prng.next() % size as u64) as usize;
        }
        let (mean, variance) = moments(&indices);
        if variance > 0.0 {
            for (mixed, sample) in crosses.iter().zip(&mut samples) {
                for (series, value) in sample
                    .iter_mut()
                    .zip(metrics(&indices, mean, variance, mixed))
                {
                    series.push(value);
                }
            }
        }
    }
    let bands = |sample: &mut Vec<f64>| {
        if sample.is_empty() {
            return Value::Null;
        }
        sample.sort_by(f64::total_cmp);
        Value::Array([0.025, 0.975].map(|p| quantile(sample, p).into()).to_vec())
    };
    let indices = samples
        .iter_mut()
        .zip(estimates)
        .map(|([first, total], [s, st])| {
            Value::object([
                ("first_order", s.into()),
                ("total_order", st.into()),
                ("first_order_bootstrap_95", bands(first)),
                ("total_order_bootstrap_95", bands(total)),
            ])
        })
        .collect();
    Ok(Value::object([
        ("indices", Value::Array(indices)),
        ("output_mean", mean.into()),
        ("output_variance", variance.into()),
        ("evaluations", (((dims + 2) * size) as f64).into()),
        (
            "estimator",
            "saltelli-jansen-joe-kuo-d6-digital-shift/v1".into(),
        ),
        (
            "interval_scope",
            "Paired-row bootstrap intervals are diagnostics. Quasi-random rows are dependent."
                .into(),
        ),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn ishigami_indices_match_the_closed_form() {
        let domain = Range { low: -PI, high: PI };
        let output = evaluate(&[domain; 3], 8192, 0, 97, |x| Ok(crate::uq::ishigami(x))).unwrap();
        let Value::Array(rows) = output.get("indices").unwrap() else {
            panic!("Missing estimates")
        };
        for (row, (first, total)) in
            rows.iter()
                .zip([(0.3139, 0.5576), (0.4424, 0.4424), (0.0, 0.2437)])
        {
            assert!(
                (crate::experiment::number(row, "first_order").unwrap() - first).abs() < 0.02,
                "{}",
                row.encode()
            );
            assert!(
                (crate::experiment::number(row, "total_order").unwrap() - total).abs() < 0.02,
                "{}",
                row.encode()
            );
        }
    }
}
