//! Gibbs energies of the three Al₂SiO₅ polymorphs.

use crate::json::Value;

pub(crate) const SOURCE: &str = "https://doi.org/10.1111/j.1525-1314.2010.00923.x";
pub(crate) const CHECK: &str = "https://pubs.usgs.gov/publication/70016652";
pub(crate) const PHASES: [&str; 3] = ["andalusite", "kyanite", "sillimanite"];
pub(crate) const MASS_G_MOL: f64 = 162.046;
pub(crate) const REFERENCE_PRESSURE_GPA: f64 = 0.0001;
const REFERENCE_T_K: f64 = 298.15;
const GAS_CONSTANT: f64 = 8.314462618;
const TIE_J_MOL: f64 = 1e-6;

struct Endmember {
    enthalpy_j_mol: f64,
    entropy_j_mol_k: f64,
    volume_cm3_mol: f64,
    cp: [f64; 4],
    expansivity_per_k: f64,
    bulk_modulus_gpa: f64,
    bulk_derivative: f64,
    bulk_second_derivative_per_gpa: f64,
}

// Original 2011 publication, Table 2a, converted to the units in Endmember.
const DATA: [Endmember; 3] = [
    Endmember {
        enthalpy_j_mol: -2_588_720.0,
        entropy_j_mol_k: 92.70,
        volume_cm3_mol: 51.53,
        cp: [277.3, -0.006588, -1_914_100.0, -2_265.6],
        expansivity_per_k: 1.81e-5,
        bulk_modulus_gpa: 144.2,
        bulk_derivative: 6.89,
        bulk_second_derivative_per_gpa: -0.048,
    },
    Endmember {
        enthalpy_j_mol: -2_593_020.0,
        entropy_j_mol_k: 83.50,
        volume_cm3_mol: 44.14,
        cp: [279.4, -0.007124, -2_055_600.0, -2_289.4],
        expansivity_per_k: 1.92e-5,
        bulk_modulus_gpa: 160.1,
        bulk_derivative: 4.05,
        bulk_second_derivative_per_gpa: -0.025,
    },
    Endmember {
        enthalpy_j_mol: -2_585_850.0,
        entropy_j_mol_k: 95.40,
        volume_cm3_mol: 49.86,
        cp: [280.2, -0.006900, -1_375_700.0, -2_399.4],
        expansivity_per_k: 1.12e-5,
        bulk_modulus_gpa: 164.0,
        bulk_derivative: 5.06,
        bulk_second_derivative_per_gpa: -0.031,
    },
];

pub(crate) fn reference_volume_cm3_mol(mineral: &str) -> Option<f64> {
    PHASES
        .iter()
        .position(|name| *name == mineral)
        .map(|index| DATA[index].volume_cm3_mol)
}

impl Endmember {
    fn gibbs(&self, pressure_gpa: f64, t: f64) -> f64 {
        let t0 = REFERENCE_T_K;
        let [cp_a, cp_b, cp_c, cp_d] = self.cp;
        let enthalpy = self.enthalpy_j_mol + cp_a * (t - t0) + cp_b * (t * t - t0 * t0) / 2.0
            - cp_c * (t.recip() - t0.recip())
            + 2.0 * cp_d * (t.sqrt() - t0.sqrt());
        let entropy = self.entropy_j_mol_k + cp_a * (t / t0).ln() + cp_b * (t - t0)
            - cp_c * (t.recip().powi(2) - t0.recip().powi(2)) / 2.0
            - 2.0 * cp_d * (t.sqrt().recip() - t0.sqrt().recip());

        // Modified Tait equation with thermal pressure, equations 1–3 and 11–13.
        let k = self.bulk_modulus_gpa;
        let kp = self.bulk_derivative;
        let kpp = self.bulk_second_derivative_per_gpa;
        let a = (1.0 + kp) / (1.0 + kp + k * kpp);
        let b = kp / k - kpp / (1.0 + kp);
        let c = 1.0 / (a * b * k);
        let theta = 10_636.0 / (self.entropy_j_mol_k / 8.0 + 6.44);
        let u0 = theta / t0;
        let cv0 = u0 * u0 * u0.exp() / u0.exp_m1().powi(2);
        let thermal_pressure = self.expansivity_per_k * k * theta / cv0
            * ((theta / t).exp_m1().recip() - u0.exp_m1().recip());
        let p = pressure_gpa - REFERENCE_PRESSURE_GPA;
        let left = 1.0 - b * thermal_pressure;
        let right = left + b * p;
        // 1 GPa cm³/mol = 1000 J/mol.
        let compression = 1000.0
            * self.volume_cm3_mol
            * ((1.0 - a) * p + a * (right.powf(1.0 - c) - left.powf(1.0 - c)) / (b * (1.0 - c)));
        enthalpy - t * entropy + compression
    }
}

fn sillimanite_disorder(pressure_gpa: f64, temperature_k: f64) -> f64 {
    // Table 2c has ΔH = W and ΔV = WV. x is the fraction exchanged on each
    // of the two tetrahedral sites, with the published entropy factor 0.25.
    let h = 4750.0 + 100.0 * (pressure_gpa - REFERENCE_PRESSURE_GPA);
    let entropy_factor = 0.5 * GAS_CONSTANT * temperature_k;
    let mut low = 0.0;
    let mut high = 0.5;
    for _ in 0..48 {
        let x: f64 = (low + high) / 2.0;
        let slope = 4.0 * h * (1.0 - 2.0 * x) + entropy_factor * (x / (1.0 - x)).ln();
        if slope > 0.0 {
            high = x;
        } else {
            low = x;
        }
    }
    let x = (low + high) / 2.0;
    4.0 * h * x * (1.0 - x) + entropy_factor * (x * x.ln() + (1.0 - x) * (-x).ln_1p())
}

pub(crate) struct Equilibrium {
    delta_g_j_mol: [f64; 3],
    stable: [bool; 3],
}

impl Equilibrium {
    pub(crate) fn at(pressure_gpa: f64, temperature_c: f64) -> Self {
        let t = temperature_c + 273.15;
        let mut energy = DATA.each_ref().map(|phase| phase.gibbs(pressure_gpa, t));
        energy[2] += sillimanite_disorder(pressure_gpa, t);
        let minimum = energy.into_iter().fold(f64::INFINITY, f64::min);
        let delta_g_j_mol = energy.map(|value| value - minimum);
        Self {
            stable: delta_g_j_mol.map(|energy| energy <= TIE_J_MOL),
            delta_g_j_mol,
        }
    }

    pub(crate) fn unique(&self) -> Option<usize> {
        match self.stable {
            [true, false, false] => Some(0),
            [false, true, false] => Some(1),
            [false, false, true] => Some(2),
            _ => None,
        }
    }

    pub(crate) fn stable_phases(&self) -> Value {
        Value::Array(
            PHASES
                .into_iter()
                .zip(self.stable)
                .filter_map(|(phase, stable)| stable.then_some(phase.into()))
                .collect(),
        )
    }

    pub(crate) fn phases(&self, inventory: f64) -> Value {
        let unique = self.unique();
        Value::Array(
            PHASES
                .into_iter()
                .enumerate()
                .map(|(index, phase)| {
                    let upper = if self.stable[index] { inventory } else { 0.0 };
                    let lower = if unique == Some(index) {
                        inventory
                    } else {
                        0.0
                    };
                    Value::object([
                        ("phase", phase.into()),
                        ("delta_g_j_mol", self.delta_g_j_mol[index].into()),
                        ("moles_per_reference_litre_min", lower.into()),
                        ("moles_per_reference_litre_max", upper.into()),
                    ])
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_phases_and_agrees_with_published_triple_point() {
        assert_eq!(Equilibrium::at(0.25, 480.0).unique(), Some(0));
        assert_eq!(Equilibrium::at(0.75, 545.0).unique(), Some(1));
        assert_eq!(Equilibrium::at(0.50, 670.0).unique(), Some(2));
        let triple = Equilibrium::at(0.43, 534.0);
        // The coordinates in the paper are rounded, and the input coefficients
        // in the tables have limited printed precision.
        assert!(
            triple.delta_g_j_mol.into_iter().all(|value| value < 20.0),
            "{:?}",
            triple.delta_g_j_mol
        );
        assert_eq!(Equilibrium::at(0.7, 700.0).unique(), Some(2));
        assert_eq!(Equilibrium::at(0.8, 700.0).unique(), Some(1));
        assert_eq!(Equilibrium::at(0.95, 800.0).unique(), Some(2));
        assert_eq!(Equilibrium::at(1.0, 800.0).unique(), Some(1));
    }
}
