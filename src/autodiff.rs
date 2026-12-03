//! One seeded tangent per evaluation, with the primal and derivative in the same units.

use crate::numerics;
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug)]
pub struct Dual {
    pub val: f64,
    pub der: f64,
}

impl Dual {
    pub const fn new(val: f64, der: f64) -> Self {
        Self { val, der }
    }

    pub fn exp(self) -> Self {
        let val = numerics::exp(self.val);
        Self::new(val, val * self.der)
    }

    pub fn ln(self) -> Self {
        Self::new(numerics::ln(self.val), self.der / self.val)
    }

    pub fn sqrt(self) -> Self {
        let val = self.val.sqrt();
        Self::new(val, self.der / (2.0 * val))
    }

    pub fn powf(self, exponent: f64) -> Self {
        if exponent == 0.0 {
            return Self::from(1.0);
        }
        (self.ln() * exponent).exp()
    }

    pub fn sin(self) -> Self {
        let (sin, cos) = numerics::sin_cos(self.val);
        Self::new(sin, cos * self.der)
    }

    pub fn cos(self) -> Self {
        let (sin, cos) = numerics::sin_cos(self.val);
        Self::new(cos, -sin * self.der)
    }
}

impl From<f64> for Dual {
    fn from(val: f64) -> Self {
        Self::new(val, 0.0)
    }
}

impl Add for Dual {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.val + rhs.val, self.der + rhs.der)
    }
}

impl Sub for Dual {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.val - rhs.val, self.der - rhs.der)
    }
}

impl Mul for Dual {
    type Output = Self;

    #[allow(clippy::suspicious_arithmetic_impl)] // Product rule.
    fn mul(self, rhs: Self) -> Self {
        Self::new(self.val * rhs.val, self.der * rhs.val + self.val * rhs.der)
    }
}

impl Div for Dual {
    type Output = Self;

    fn div(self, rhs: Self) -> Self {
        let val = self.val / rhs.val;
        Self::new(val, (self.der - val * rhs.der) / rhs.val)
    }
}

impl Neg for Dual {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.val, -self.der)
    }
}

macro_rules! scalar_rhs {
    ($trait:ident, $method:ident) => {
        impl $trait<f64> for Dual {
            type Output = Self;

            fn $method(self, rhs: f64) -> Self {
                self.$method(Self::from(rhs))
            }
        }
    };
}
scalar_rhs!(Add, add);
scalar_rhs!(Sub, sub);
scalar_rhs!(Mul, mul);
scalar_rhs!(Div, div);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_composition_matches_a_centered_reference() {
        let x = Dual::new(1.3, 1.0);
        let y = (x.powf(2.3) + x.sin()) / (x.cos() + x.sqrt());
        let reference = |x: f64| (x.powf(2.3) + x.sin()) / (x.cos() + x.sqrt());
        let h = 2e-5;
        let differenced = (reference(x.val + h) - reference(x.val - h)) / (2.0 * h);
        assert!((y.val - reference(x.val)).abs() < 1e-14);
        assert!((y.der - differenced).abs() < 2e-9);
    }
}
