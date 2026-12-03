mod coupled;

use super::Range;
use crate::{
    autodiff::Dual,
    experiment::{field, fields, label, list},
    export::parse_scenario,
    json::Value,
    packs::Pack,
    research::{bounded, count},
    scalar_math::ScalarMath,
    science::{self, Scenario},
    thermal::Column,
};
use coupled::Coupled;

const CALCITE: [(&str, Range); 3] = [
    (
        "rate_molm2s",
        Range {
            low: 0.0,
            high: 0.001,
        },
    ),
    (
        "area_m2kg",
        Range {
            low: 0.0,
            high: 1000.0,
        },
    ),
    (
        "ph",
        Range {
            low: 4.0,
            high: 10.0,
        },
    ),
];
const THERMAL: [(&str, Range); 4] = [
    (
        "base_temperature_c",
        Range {
            low: 80.0,
            high: 1600.0,
        },
    ),
    (
        "conductivity_w_m_k",
        Range {
            low: 0.5,
            high: 8.0,
        },
    ),
    (
        "surface_heat_production_uw_m3",
        Range {
            low: 0.0,
            high: 8.0,
        },
    ),
    (
        "velocity_km_myr",
        Range {
            low: -50.0,
            high: 50.0,
        },
    ),
];

pub(super) struct Calcite {
    scenario: Scenario,
    steps: usize,
    times: Vec<f64>,
}

pub(super) struct Thermal<'a> {
    column: &'a Value,
    depth: f64,
    velocity: f64,
    step: f64,
    times: Vec<f64>,
    output_indices: Vec<usize>,
    cells: usize,
}

pub(super) enum Forward<'a> {
    Calcite(Calcite),
    Thermal(Thermal<'a>),
    Coupled(Coupled<'a>),
}

fn ordered(times: &[f64]) -> Result<(), String> {
    if times.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err("Enter evaluation times in nondecreasing order.".into());
    }
    Ok(())
}

impl<'a> Forward<'a> {
    pub(super) fn read(request: &'a Value, installed: &'a [&'a Pack]) -> Result<Self, String> {
        match label(request, "kind")? {
            "calcite" => {
                fields(
                    request,
                    "calcite kinetics model",
                    &["kind", "scenario", "times_hours", "steps_per_interval"],
                )?;
                let scenario = parse_scenario(field(request, "scenario")?)?;
                let times: Vec<_> = list(field(request, "times_hours")?, "hours", 1, 64)?
                    .iter()
                    .map(|v| {
                        v.number()
                            .filter(|x| (0.0..=scenario.hours).contains(x))
                            .ok_or("Enter times within the scenario duration.")
                    })
                    .collect::<Result<_, _>>()?;
                ordered(&times)?;
                Ok(Self::Calcite(Calcite {
                    scenario,
                    times,
                    steps: count(request, "steps_per_interval", 1, 256)?,
                }))
            }
            "thermal-column" => {
                fields(
                    request,
                    "thermal history model",
                    &[
                        "kind",
                        "column",
                        "initial_depth_km",
                        "velocity_km_myr",
                        "maximum_step_myr",
                        "samples",
                    ],
                )?;
                let column = field(request, "column")?;
                let depth = Column::read(column, ScalarMath::Portable)?.depth_km();
                let mut times = Vec::new();
                let mut output_indices = Vec::new();
                for row in list(field(request, "samples")?, "thermal history samples", 1, 64)? {
                    fields(row, "thermal sample", &["time_myr", "quantity"])?;
                    times.push(bounded(row, "time_myr", 0.0, 500.0)?);
                    output_indices.push(match label(row, "quantity")? {
                        "temperature_c" => 0,
                        "surface_heat_flow_mw_m2" => 1,
                        _ => return Err("Choose temperature_c or surface_heat_flow_mw_m2.".into()),
                    });
                }
                ordered(&times)?;
                Ok(Self::Thermal(Thermal {
                    column,
                    times,
                    output_indices,
                    cells: count(column, "cells", 8, 512)?,
                    depth: bounded(request, "initial_depth_km", 0.0, depth)?,
                    velocity: bounded(request, "velocity_km_myr", -50.0, 50.0)?,
                    step: bounded(request, "maximum_step_myr", 0.001, 10.0)?,
                }))
            }
            "coupled-transect" => Ok(Self::Coupled(Coupled::read(request, installed)?)),
            _ => Err(
                "Choose calcite, thermal-column or coupled-transect for a physical forward model."
                    .into(),
            ),
        }
    }

    pub(super) fn version(&self) -> &'static str {
        match self {
            Self::Calcite(_) => science::TANGENT_MODEL,
            Self::Thermal(_) => "thermal-column-tangent/v1",
            Self::Coupled(_) => "coupled-transect-uq/1",
        }
    }

    pub(super) fn identifiability(&self) -> &'static str {
        match self {
            Self::Calcite(_) => {
                "The trajectory constrains the product of kinetic rate and reactive area. Independent priors or measurements are required to distinguish the two."
            }
            Self::Thermal(_) => {
                "The column uses fixed thermal boundaries and constant parcel velocity. The inferred parameters are conditional on these assumptions."
            }
            Self::Coupled(_) => {
                "Inferred parameters are conditional on the pinned assay, burial resolution, process assumptions and independent observation errors."
            }
        }
    }

    pub(super) fn domain(&self, name: &str) -> Result<Range, String> {
        let allowed: &[(&str, Range)] = match self {
            Self::Calcite(_) => &CALCITE,
            Self::Thermal(_) => &THERMAL,
            Self::Coupled(model) => return model.domain(name),
        };
        allowed
            .iter()
            .find_map(|&(key, range)| (key == name).then_some(range))
            .ok_or_else(|| format!("{name} is outside the adjustable parameters for this model."))
    }

    pub(super) fn budget(&self, evaluations: usize) -> Result<(), String> {
        let (work, limit): (usize, usize) = match self {
            Self::Calcite(model) => (model.steps * model.times.len() * 56, 200_000_000),
            Self::Thermal(model) => {
                let time = model.times.last().copied().unwrap_or(0.0);
                (
                    model.cells * ((time / model.step).ceil() as usize + model.times.len()),
                    100_000_000,
                )
            }
            Self::Coupled(model) => return model.budget(evaluations),
        };
        if work.saturating_mul(evaluations) > limit {
            return Err("The selected trajectory resolution and evaluation count exceed the model compute budget.".into());
        }
        Ok(())
    }

    pub(super) fn observation_count(&self) -> usize {
        match self {
            Self::Calcite(model) => model.times.len(),
            Self::Thermal(model) => model.times.len(),
            Self::Coupled(model) => model.observation_count(),
        }
    }

    pub(super) fn observable(&self, index: usize) -> (&'static str, &'static str) {
        match self {
            Self::Calcite(_) => ("net_calcite_dissolution", "mol/kg water"),
            Self::Thermal(model) if model.output_indices[index] == 0 => ("temperature", "°C"),
            Self::Thermal(_) => ("surface_heat_flow", "mW/m²"),
            Self::Coupled(model) => model.observable(index),
        }
    }

    pub(super) fn trace(
        &self,
        keys: &[&str],
        values: &[f64],
        seed: Option<&str>,
    ) -> Result<Vec<Dual>, String> {
        match self {
            Self::Calcite(model) => {
                let mut input = model.scenario;
                for (&key, &value) in keys.iter().zip(values) {
                    match key {
                        "rate_molm2s" => input.rate = value,
                        "area_m2kg" => input.area = value,
                        "ph" => input.ph = value,
                        _ => return Err(format!("Unsupported calcite parameter {key}.")),
                    }
                }
                let tangent = CALCITE.map(|(key, _)| f64::from(seed == Some(key)));
                Ok(
                    science::tangent_trajectory(input, &model.times, model.steps, tangent)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .map(|p| p + input.calcium)
                        .collect(),
                )
            }
            Self::Thermal(model) => {
                let Value::Object(mut column) = model.column.clone() else {
                    return Err("Read a thermal column object.".into());
                };
                let mut velocity = model.velocity;
                for (&key, &value) in keys.iter().zip(values) {
                    if key == "velocity_km_myr" {
                        velocity = value;
                    } else {
                        column.insert(key.into(), value.into());
                    }
                }
                let tangent = THERMAL.map(|(key, _)| f64::from(seed == Some(key)));
                let column = Column::read(&Value::Object(column), ScalarMath::Portable)?;
                Ok(column
                    .tangent_trajectory(model.depth, velocity, &model.times, model.step, tangent)?
                    .into_iter()
                    .zip(&model.output_indices)
                    .map(|(sample, &i)| sample[i])
                    .collect())
            }
            Self::Coupled(_) => {
                Err("Use Sobol analysis or inversion for the coupled phase-switching model.".into())
            }
        }
    }

    pub(super) fn predict(&self, keys: &[&str], values: &[f64]) -> Result<Vec<f64>, String> {
        if let Self::Coupled(model) = self {
            return model.predict(keys, values);
        }
        self.trace(keys, values, None)?
            .into_iter()
            .map(|value| {
                value
                    .val
                    .is_finite()
                    .then_some(value.val)
                    .ok_or_else(|| "A forward prediction exceeded the finite output domain.".into())
            })
            .collect()
    }

    pub(super) fn scalar(&self, keys: &[&str], values: &[f64]) -> Result<f64, String> {
        self.predict(keys, values)?
            .into_iter()
            .next_back()
            .ok_or_else(|| "Select at least one model sample.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn calcite_tangent_matches_centered_forward_perturbations() {
        let model = Forward::read(&CALCITE_INPUT, &[]).unwrap();
        for (name, value, step) in [
            ("rate_molm2s", 2.8e-8, 1e-13),
            ("area_m2kg", 1.1, 1e-5),
            ("ph", 7.65, 3e-6),
        ] {
            let tangent = model.trace(&[name], &[value], Some(name)).unwrap()[0].der;
            let left = model.scalar(&[name], &[value - step]).unwrap();
            let right = model.scalar(&[name], &[value + step]).unwrap();
            let reference = (right - left) / (2.0 * step);
            assert!(
                (tangent - reference).abs() < 2e-8 * reference.abs(),
                "{name}: {tangent} vs {reference}"
            );
        }
    }

    static CALCITE_INPUT: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        json::parse(r#"{"kind":"calcite","scenario":{},"times_hours":[8],"steps_per_interval":32}"#)
            .unwrap()
    });
}
