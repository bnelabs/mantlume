//! One-dimensional conductive and advective heat transport in a surface-following column.

use crate::experiment::{fields, label, number};
use crate::json::Value;
use crate::scalar_math::ScalarMath;

const SECONDS_PER_MYR: f64 = 1e6 * 365.25 * 24.0 * 3600.0;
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
            for _ in 0..(elapsed_myr / dt) as usize {
                column.step(&mut computed, dt, 0.0);
            }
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
            for _ in 0..80 {
                column.step(&mut computed, 0.125, velocity);
            }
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
