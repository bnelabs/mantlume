//! Portable scalar operations for new numerical models.

use crate::scalar_math::ScalarMath;

pub(crate) fn exp(x: f64) -> f64 {
    if !x.is_finite() {
        return if x == f64::NEG_INFINITY { 0.0 } else { x };
    }
    if x > 0.0 {
        1.0 / ScalarMath::Portable.exp(-x)
    } else {
        ScalarMath::Portable.exp(x)
    }
}

pub(crate) fn exp_m1(x: f64) -> f64 {
    if x.abs() <= 0.3466 {
        ScalarMath::Portable.exp_m1(x)
    } else {
        exp(x) - 1.0
    }
}

pub(crate) fn ln(x: f64) -> f64 {
    ScalarMath::Portable.ln(x)
}

pub(crate) fn ln_1p(x: f64) -> f64 {
    let shifted = 1.0 + x;
    if shifted == 1.0 {
        x
    } else {
        ln(shifted) * (x / (shifted - 1.0))
    }
}

/// Evaluate on the reduced interval [-π/4, π/4], with a fixed summation order.
pub(crate) fn sin_cos(angle: f64) -> (f64, f64) {
    let reduced = angle % std::f64::consts::TAU;
    let quadrant = (reduced / std::f64::consts::FRAC_PI_2).round();
    let x = reduced - quadrant * std::f64::consts::FRAC_PI_2;
    let xx = x * x;
    let (mut s, mut c) = (1.0, 1.0);
    for k in (1..=10).rev() {
        s = 1.0 - xx * s / f64::from(2 * k * (2 * k + 1));
        c = 1.0 - xx * c / f64::from(2 * k * (2 * k - 1));
    }
    let s = s * x;
    match (quadrant as i32).rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

// Lanczos approximation with g = 7 on x >= 0.5.
fn log_gamma(x: f64) -> f64 {
    let coefficient = [
        676.5203681218851,
        -1259.1392167224028,
        771.3234287776531,
        -176.6150291621406,
        12.507343278686905,
        -0.13857109526572012,
        9.984369578019572e-6,
        1.5056327351493116e-7,
    ];
    let z = x - 1.0;
    let sum = coefficient
        .iter()
        .enumerate()
        .fold(0.9999999999998099, |acc, (i, c)| {
            acc + c / (z + (i + 1) as f64)
        });
    let shifted = z + 7.5;
    0.9189385332046727 + (z + 0.5) * ln(shifted) - shifted + ln(sum)
}

/// P(Chi-square >= statistic) for positive integer degrees of freedom.
pub(crate) fn chi_square_tail(statistic: f64, dof: usize) -> f64 {
    if !statistic.is_finite() {
        return 0.0;
    }
    if statistic <= 0.0 {
        return 1.0;
    }
    let shape = dof as f64 * 0.5;
    let x = statistic * 0.5;
    if x == 0.0 {
        return 1.0;
    }
    let factor = exp(shape * ln(x) - x - log_gamma(shape));
    if x < shape + 1.0 {
        let mut term = 1.0 / shape;
        let mut sum = term;
        for n in 1..=10_000 {
            term *= x / (shape + f64::from(n));
            sum += term;
            if term <= 2e-15 * sum {
                break;
            }
        }
        (1.0 - factor * sum).clamp(0.0, 1.0)
    } else {
        const TINY: f64 = 1e-300;
        let safe = |x: f64| if x.abs() < TINY { TINY.copysign(x) } else { x };
        let mut b = x + 1.0 - shape;
        let mut c = 1.0 / TINY;
        let mut d = 1.0 / b;
        let mut fraction = d;
        for i in 1..=10_000 {
            let i = f64::from(i);
            let a = i * (shape - i);
            b += 2.0;
            d = 1.0 / safe(a * d + b);
            c = safe(b + a / c);
            let change = d * c;
            fraction *= change;
            if (change - 1.0).abs() <= 2e-15 {
                break;
            }
        }
        (factor * fraction).clamp(0.0, 1.0)
    }
}

/// Jacobi eigendecomposition of a symmetric matrix. Return descending
/// eigenvalues and a matrix whose columns are the corresponding eigenvectors.
pub(crate) fn symmetric_eigen(mut matrix: Vec<Vec<f64>>) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = matrix.len();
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
    let values = order.iter().map(|&index| matrix[index][index]).collect();
    let vectors = eigenvectors
        .iter()
        .map(|row| order.iter().map(|&index| row[index]).collect())
        .collect();
    (values, vectors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_small_arguments_and_exact_chi_square_controls() {
        assert!((chi_square_tail(3.841458820694124, 1) - 0.05).abs() < 1e-13);
        assert!((chi_square_tail(5.991464547107982, 2) - 0.05).abs() < 1e-13);
        assert!((exp_m1(4.5) - 4.5_f64.exp_m1()).abs() < 1e-12);
        assert!((ln_1p(1e-18) - 1e-18).abs() < 1e-33);
    }
}
