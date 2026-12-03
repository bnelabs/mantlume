//! One-dimensional conductive and advective heat transport in a surface-following column.

use crate::autodiff::Dual;
use crate::experiment::{fields, label, number};
use crate::json::Value;
use crate::scalar_math::ScalarMath;

const SECONDS_PER_MYR: f64 = 1e6 * 365.25 * 24.0 * 3600.0;

pub(crate) struct HeatBudget {
    initial_storage_j_m2: f64,
    pub(crate) conductive_j_m2: f64,
    pub(crate) advective_j_m2: f64,
    pub(crate) radiogenic_j_m2: f64,
}

pub(crate) struct Column {
    cells: usize,
    depth_km: f64,
    conductivity: f64,
    heat_capacity: f64,
    surface: f64,
    base: f64,
    heat_surface_w_m3: f64,
    heat_scale_m: f64,
    math: ScalarMath,
}

pub(crate) fn bounded(input: &Value, key: &str, min: f64, max: f64) -> Result<f64, String> {
    let value = number(input, key)?;
    if !(min..=max).contains(&value) {
        return Err(format!("{key} must be in {min}–{max}."));
    }
    Ok(value)
}

impl Column {
    pub(crate) fn read(input: &Value, math: ScalarMath) -> Result<Self, String> {
        fields(
            input,
            "thermal column",
            &[
                "depth_km",
                "cells",
                "conductivity_w_m_k",
                "volumetric_heat_capacity_j_m3_k",
                "surface_temperature_c",
                "base_temperature_c",
                "surface_heat_production_uw_m3",
                "heat_production_scale_km",
                "source",
            ],
        )?;
        label(input, "source")?;
        let cells = bounded(input, "cells", 8.0, 512.0)?;
        if cells.fract() != 0.0 {
            return Err("Use a whole number of thermal cells.".into());
        }
        let surface = bounded(input, "surface_temperature_c", -20.0, 80.0)?;
        let base = bounded(input, "base_temperature_c", 80.0, 1600.0)?;
        Ok(Self {
            cells: cells as usize,
            depth_km: bounded(input, "depth_km", 10.0, 150.0)?,
            conductivity: bounded(input, "conductivity_w_m_k", 0.5, 8.0)?,
            heat_capacity: bounded(input, "volumetric_heat_capacity_j_m3_k", 1e6, 8e6)?,
            surface,
            base,
            heat_surface_w_m3: bounded(input, "surface_heat_production_uw_m3", 0.0, 8.0)? * 1e-6,
            heat_scale_m: bounded(input, "heat_production_scale_km", 0.5, 100.0)? * 1000.0,
            math,
        })
    }

    pub(crate) fn depth_km(&self) -> f64 {
        self.depth_km
    }

    /// Seed order is basal temperature, conductivity, surface heat production
    /// in µW/m³ and parcel velocity in km/Myr.
    pub(crate) fn tangent_trajectory(
        &self,
        initial_depth_km: f64,
        velocity_km_myr: f64,
        times_myr: &[f64],
        maximum_step_myr: f64,
        seed: [f64; 4],
    ) -> Result<Vec<[Dual; 2]>, String> {
        let [base, conductivity, production, velocity] = seed;
        let base = Dual::new(self.base, base);
        let conductivity = Dual::new(self.conductivity, conductivity);
        let production = Dual::new(self.heat_surface_w_m3, production * 1e-6);
        let velocity = Dual::new(velocity_km_myr, velocity);
        let dz = self.dz_m();
        let sources: Vec<_> = (0..=self.cells)
            .map(|index| self.math.exp(-(index as f64) * dz / self.heat_scale_m))
            .collect();
        let steady_end = -self
            .math
            .exp_m1(-self.depth_km * 1000.0 / self.heat_scale_m);
        let heat = production * self.heat_scale_m.powi(2) / conductivity;
        let mut profile: Vec<_> = (0..=self.cells)
            .map(|j| {
                let fraction = j as f64 / self.cells as f64;
                let shape =
                    -self.math.exp_m1(-(j as f64) * dz / self.heat_scale_m) - fraction * steady_end;
                (base - self.surface) * fraction + self.surface + heat * shape
            })
            .collect();
        let mut upper_reduced = vec![Dual::from(0.0); self.cells];
        let mut time = 0.0;
        let mut output = Vec::with_capacity(times_myr.len());
        let mut steps = 0;
        for &end in times_myr {
            if !end.is_finite() || end < time {
                return Err("Use nondecreasing times in Myr.".into());
            }
            let depth = velocity * end + initial_depth_km;
            if !(0.0..=self.depth_km).contains(&depth.val) {
                return Err("The tracked parcel leaves the modeled thermal column.".into());
            }
            let count = ((end - time) / maximum_step_myr).ceil() as usize;
            if count > 8192 - steps {
                return Err("The thermal trajectory exceeds 8192 time steps.".into());
            }
            steps += count;
            if count > 0 {
                let dt_myr = (end - time) / count as f64;
                let dt = dt_myr * SECONDS_PER_MYR;
                let diffusion = conductivity * dt / (self.heat_capacity * dz * dz);
                let advection = velocity * 1000.0 * dt_myr / dz;
                let (downward, upward) = if velocity.val >= 0.0 {
                    (advection, 0.0.into())
                } else {
                    (0.0.into(), -advection)
                };
                let lower = -diffusion - downward;
                let upper = -diffusion - upward;
                let diagonal = -lower - upper + 1.0;
                let heat_rate = production * dt / self.heat_capacity;
                for _ in 0..count {
                    profile[0] = self.surface.into();
                    profile[self.cells] = base;
                    for j in 1..self.cells {
                        let mut rhs = profile[j] + heat_rate * sources[j] - lower * profile[j - 1];
                        if j + 1 == self.cells {
                            rhs = rhs - upper * base;
                        }
                        let pivot = diagonal - lower * upper_reduced[j - 1];
                        upper_reduced[j] = upper / pivot;
                        profile[j] = rhs / pivot;
                    }
                    for j in (1..self.cells - 1).rev() {
                        profile[j] = profile[j] - upper_reduced[j] * profile[j + 1];
                    }
                }
            }
            let position = depth * 1000.0 / dz;
            let cell = (position.val as usize).min(self.cells - 1);
            let temperature =
                profile[cell] + (position - cell as f64) * (profile[cell + 1] - profile[cell]);
            let top_gradient = (profile[1] * 4.0 - profile[0] * 3.0 - profile[2]) / (2.0 * dz);
            output.push([temperature, conductivity * top_gradient * 1000.0]);
            time = end;
        }
        Ok(output)
    }

    pub(crate) fn method(&self) -> &'static str {
        match self.math {
            ScalarMath::Legacy => "column-backward-euler-upwind/v1",
            ScalarMath::Portable => "column-backward-euler-upwind/v2",
        }
    }

    fn dz_m(&self) -> f64 {
        self.depth_km * 1000.0 / self.cells as f64
    }

    pub(crate) fn initial_profile(&self) -> Vec<f64> {
        let steady_end = -self
            .math
            .exp_m1(-self.depth_km * 1000.0 / self.heat_scale_m);
        let heat = self.heat_surface_w_m3 * self.heat_scale_m.powi(2) / self.conductivity;
        (0..=self.cells)
            .map(|i| {
                let z = i as f64 * self.dz_m();
                let fraction = i as f64 / self.cells as f64;
                let radiogenic =
                    heat * (-self.math.exp_m1(-z / self.heat_scale_m) - fraction * steady_end);
                self.surface + (self.base - self.surface) * fraction + radiogenic
            })
            .collect()
    }

    pub(crate) fn sample(&self, profile: &[f64], depth_km: f64) -> f64 {
        let point = depth_km * 1000.0 / self.dz_m();
        let cell = (point as usize).min(self.cells - 1);
        let fraction = (point - cell as f64).clamp(0.0, 1.0);
        profile[cell] + fraction * (profile[cell + 1] - profile[cell])
    }

    pub(crate) fn step(&self, profile: &mut [f64], dt_myr: f64, velocity_km_myr: f64) {
        let dt = dt_myr * SECONDS_PER_MYR;
        let dz = self.dz_m();
        let diffusion = dt * self.conductivity / (self.heat_capacity * dz * dz);
        let advection = velocity_km_myr * 1000.0 * dt_myr / dz;
        let lower = -diffusion - advection.max(0.0);
        let upper = -diffusion - (-advection).max(0.0);
        let diagonal = 1.0 - lower - upper;
        let heat_scale = dt * self.heat_surface_w_m3 / self.heat_capacity;
        let mut reduced_upper = vec![0.0; self.cells];
        profile[0] = self.surface;
        profile[self.cells] = self.base;
        for j in 1..self.cells {
            let heating = heat_scale * self.math.exp(-(j as f64) * dz / self.heat_scale_m);
            let mut rhs = profile[j] + heating - lower * profile[j - 1];
            if j + 1 == self.cells {
                rhs -= upper * self.base;
            }
            let pivot = diagonal - lower * reduced_upper[j - 1];
            reduced_upper[j] = upper / pivot;
            profile[j] = rhs / pivot;
        }
        for j in (1..self.cells - 1).rev() {
            profile[j] -= reduced_upper[j] * profile[j + 1];
        }
    }

    fn cell_heat_capacity_j_m2_k(&self) -> f64 {
        self.heat_capacity * self.dz_m()
    }

    fn storage_j_m2(&self, profile: &[f64]) -> f64 {
        self.cell_heat_capacity_j_m2_k() * profile[1..self.cells].iter().sum::<f64>()
    }

    pub(crate) fn heat_budget(&self, profile: &[f64]) -> HeatBudget {
        HeatBudget {
            initial_storage_j_m2: self.storage_j_m2(profile),
            conductive_j_m2: 0.0,
            advective_j_m2: 0.0,
            radiogenic_j_m2: 0.0,
        }
    }

    pub(crate) fn step_with_budget(
        &self,
        profile: &mut [f64],
        dt_myr: f64,
        velocity_km_myr: f64,
        budget: &mut HeatBudget,
    ) {
        self.step(profile, dt_myr, velocity_km_myr);
        let dt = dt_myr * SECONDS_PER_MYR;
        let dz = self.dz_m();
        budget.conductive_j_m2 += self.conductivity * dt / dz
            * (self.surface - profile[1] + self.base - profile[self.cells - 1]);
        let advective_temperature_difference = if velocity_km_myr >= 0.0 {
            self.surface - profile[self.cells - 1]
        } else {
            profile[1] - self.base
        };
        budget.advective_j_m2 += self.heat_capacity
            * (1000.0 * velocity_km_myr * dt_myr)
            * advective_temperature_difference;
        budget.radiogenic_j_m2 += dt
            * dz
            * self.heat_surface_w_m3
            * (1..self.cells)
                .map(|j| self.math.exp(-(j as f64) * dz / self.heat_scale_m))
                .sum::<f64>();
    }

    pub(crate) fn deposit_heat(&self, profile: &mut [f64], depth_km: f64, energy_j_m2: f64) {
        if energy_j_m2 != 0.0 {
            let cell =
                ((depth_km * 1000.0 / self.dz_m()).round() as usize).clamp(1, self.cells - 1);
            profile[cell] += energy_j_m2 / self.cell_heat_capacity_j_m2_k();
        }
    }

    pub(crate) fn close_heat_budget(
        &self,
        profile: &[f64],
        budget: &HeatBudget,
        deposited_j_m2: f64,
    ) -> (f64, f64, f64) {
        let storage_change_j_m2 = self.storage_j_m2(profile) - budget.initial_storage_j_m2;
        let residual_j_m2 = storage_change_j_m2
            - budget.conductive_j_m2
            - budget.advective_j_m2
            - budget.radiogenic_j_m2
            - deposited_j_m2;
        (
            storage_change_j_m2,
            residual_j_m2,
            residual_j_m2 / self.cell_heat_capacity_j_m2_k(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn benchmark_column() -> Column {
        Column {
            cells: 192,
            depth_km: 48.0,
            conductivity: 2.65,
            heat_capacity: 2.8e6,
            surface: 15.0,
            base: 1015.0,
            heat_surface_w_m3: 0.0,
            heat_scale_m: 18_000.0,
            math: ScalarMath::Portable,
        }
    }

    #[test]
    fn analytical_transient_heat_solution_and_time_refinement() {
        let column = benchmark_column();
        let elapsed_myr = 8.0;
        let baseline = column.initial_profile();
        let wave = |node: usize| 80.0 * (PI * node as f64 / column.cells as f64).sin();
        let decay = (-column.conductivity / column.heat_capacity
            * (PI / (1000.0 * column.depth_km)).powi(2)
            * elapsed_myr
            * SECONDS_PER_MYR)
            .exp();
        let mut error = Vec::new();
        for dt in [0.25, 0.125, 0.0625] {
            let mut computed: Vec<_> = baseline
                .iter()
                .enumerate()
                .map(|(i, t)| t + wave(i))
                .collect();
            let mut with_budget = computed.clone();
            let mut budget = column.heat_budget(&with_budget);
            for _ in 0..(elapsed_myr / dt) as usize {
                column.step(&mut computed, dt, 0.0);
                column.step_with_budget(&mut with_budget, dt, 0.0, &mut budget);
            }
            assert_eq!(with_budget, computed);
            let (_, _, residual_c) = column.close_heat_budget(&with_budget, &budget, 0.0);
            // The budget spans the whole trajectory and sums roundoff from
            // up to 128 solves over 191 interior cells.
            assert!(residual_c.abs() < 1e-7, "{residual_c:.3e} °C");
            error.push(
                computed
                    .iter()
                    .zip(&baseline)
                    .enumerate()
                    .map(|(i, (t, base))| (t - base - wave(i) * decay).abs())
                    .fold(0.0, f64::max),
            );
        }
        println!("Thermal sine benchmark maximum errors in C: {error:?}");
        assert!(error[2] < 0.15 && error[2] < 0.55 * error[1] && error[1] < 0.55 * error[0]);
    }

    #[test]
    fn analytical_advective_steady_profile_is_preserved_under_burial_and_uplift() {
        let column = benchmark_column();
        for velocity in [-0.32, 0.32] {
            let velocity_m_s = velocity * 1000.0 / SECONDS_PER_MYR;
            let peclet = velocity_m_s * (1000.0 * column.depth_km) * column.heat_capacity
                / column.conductivity;
            let exact: Vec<_> = (0..=column.cells)
                .map(|j| {
                    column.surface
                        + (column.base - column.surface)
                            * (peclet * j as f64 / column.cells as f64).exp_m1()
                            / peclet.exp_m1()
                })
                .collect();
            let mut computed = exact.clone();
            let mut with_budget = exact.clone();
            let mut budget = column.heat_budget(&with_budget);
            for _ in 0..80 {
                column.step(&mut computed, 0.125, velocity);
                column.step_with_budget(&mut with_budget, 0.125, velocity, &mut budget);
            }
            assert_eq!(with_budget, computed);
            let heat_j_m2 = -5.0e9;
            column.deposit_heat(&mut with_budget, 22.43, heat_j_m2);
            let (_, _, residual_c) = column.close_heat_budget(&with_budget, &budget, heat_j_m2);
            assert!(residual_c.abs() < 1e-7, "{residual_c:.3e} °C");
            let error = computed
                .iter()
                .zip(&exact)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            println!(
                "Steady advective benchmark at {velocity:+.2} km/Myr, maximum error {error:.7} C"
            );
            assert!(error < 0.1);
        }
    }
}
