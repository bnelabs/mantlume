//! Deterministic transcendental functions for the versioned metapelite model.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScalarMath {
    Legacy,
    Portable,
}

const LN_2_HI: f64 = 0.6931471803691238;
const LN_2_LO: f64 = 1.9082149292705877e-10;

impl ScalarMath {
    pub(crate) fn ln(self, value: f64) -> f64 {
        match self {
            Self::Legacy => value.ln(),
            Self::Portable => portable_ln(value),
        }
    }

    pub(crate) fn exp(self, value: f64) -> f64 {
        match self {
            Self::Legacy => value.exp(),
            Self::Portable => portable_exp(value),
        }
    }

    pub(crate) fn exp_m1(self, value: f64) -> f64 {
        match self {
            Self::Legacy => value.exp_m1(),
            Self::Portable if value >= -0.3466 => value * taylor_exp(value),
            Self::Portable => portable_exp(value) - 1.0,
        }
    }

    pub(crate) fn latitude_cos(self, degrees: f64) -> f64 {
        let radians = degrees.to_radians();
        match self {
            Self::Legacy => radians.cos(),
            Self::Portable => {
                let squared = radians * radians;
                let mut series = 1.0;
                for n in (1..=10).rev() {
                    let denominator = f64::from(2 * n * (2 * n - 1));
                    series = 1.0 - (squared / denominator) * series;
                }
                series
            }
        }
    }

    pub(crate) fn planar_length(self, x: f64, y: f64) -> f64 {
        match self {
            Self::Legacy => x.hypot(y),
            Self::Portable => (x * x + y * y).sqrt(),
        }
    }
}

fn portable_ln(value: f64) -> f64 {
    debug_assert!(value.is_finite() && value > 0.0);
    let (value, adjustment) = if value < f64::MIN_POSITIVE {
        (value * 18_014_398_509_481_984.0, -54)
    } else {
        (value, 0)
    };
    let bits = value.to_bits();
    let mut exponent = (bits >> 52) as i32 - 1023 + adjustment;
    let mut mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023_u64 << 52));
    if mantissa > std::f64::consts::SQRT_2 {
        mantissa *= 0.5;
        exponent += 1;
    }
    // NIST DLMF 4.6.4. The reduced argument has absolute value at most 0.172.
    let ratio = (mantissa - 1.0) / (mantissa + 1.0);
    let square = ratio * ratio;
    let mut series = 1.0 / 25.0;
    for term in (1..25).step_by(2).rev() {
        series = 1.0 / f64::from(term) + square * series;
    }
    f64::from(exponent) * LN_2_HI + (2.0 * ratio * series + f64::from(exponent) * LN_2_LO)
}

fn taylor_exp(reduced: f64) -> f64 {
    let mut series = 1.0;
    for term in (2..=16).rev() {
        series = 1.0 + reduced / f64::from(term) * series;
    }
    series
}

fn portable_exp(value: f64) -> f64 {
    debug_assert!(value.is_finite() && value <= 0.0);
    if value < -746.0 {
        return 0.0;
    }
    let k = (value * std::f64::consts::LOG2_E).round();
    let reduced = (value - k * LN_2_HI) - k * LN_2_LO;
    let series = 1.0 + reduced * taylor_exp(reduced);
    let exponent = k as i32;
    let power_of_two = |n: i32| f64::from_bits(((n + 1023) as u64) << 52);
    if exponent >= -1022 {
        series * power_of_two(exponent)
    } else {
        series * power_of_two(exponent + 1022) * f64::MIN_POSITIVE
    }
}

#[cfg(test)]
mod tests {
    use super::{ScalarMath, portable_ln};

    #[test]
    fn reduced_series_matches_independent_precision_controls() {
        // Rounded Python Decimal results at 100 decimal digits from exact binary64 inputs.
        let cases = [
            (0.1, -2.3025850929940455),
            (0.9999999999999999, -1.1102230246251565e-16),
            (1.0000000000000002, 2.2204460492503128e-16),
            (std::f64::consts::SQRT_2, 0.3465735902799727),
            (2.0, std::f64::consts::LN_2),
        ];
        for (argument, expected) in cases {
            assert!(portable_ln(argument).to_bits().abs_diff(expected.to_bits()) <= 2);
        }
        for (argument, expected) in [
            (-1e-14, 0.99999999999999_f64),
            (-1.0, 0.36787944117144233),
            (-300.0, 5.148200222412013e-131),
            (-745.0, f64::from_bits(1)),
            (-750.0, 0.0),
        ] {
            assert!(
                ScalarMath::Portable
                    .exp(argument)
                    .to_bits()
                    .abs_diff(expected.to_bits())
                    <= 2
            );
        }
        assert_eq!(
            ScalarMath::Portable.exp_m1(-1e-19).to_bits(),
            (-1e-19_f64).to_bits()
        );
        assert!((ScalarMath::Portable.latitude_cos(60.0) - 0.5).abs() <= 2.0 * f64::EPSILON);
        assert!(ScalarMath::Portable.latitude_cos(90.0).abs() <= 2.0 * f64::EPSILON);
        assert_eq!(ScalarMath::Portable.planar_length(3.0, 4.0), 5.0);
    }
}
