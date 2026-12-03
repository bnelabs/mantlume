//! Subsidence by solid-volume-conserving backstripping.

use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    numerics::{exp, exp_m1},
    packs::Pack,
    project::study,
    research::{bounded, receipt},
    scalar_math::ScalarMath,
    science::bisect,
    thermal::Column,
};

pub(crate) const FORMAT: &str = "palikoi-basin-backstripping/1";
const SECONDS_PER_MYR: f64 = 3.15576e13;

#[derive(Clone, Copy)]
struct Lithology {
    initial_porosity: f64,
    rate: f64,
    grain_density: f64,
}

impl Lithology {
    fn read(layer: &Value) -> Result<Self, String> {
        if let Some(custom) = layer.get("compaction") {
            fields(
                custom,
                "compaction law",
                &[
                    "surface_porosity",
                    "inverse_scale_m",
                    "grain_density_kg_m3",
                    "source",
                ],
            )?;
            label(custom, "source")?;
            return Ok(Self {
                initial_porosity: bounded(custom, "surface_porosity", 0.0, 0.9)?,
                rate: bounded(custom, "inverse_scale_m", 1e-8, 0.1)?,
                grain_density: bounded(custom, "grain_density_kg_m3", 1800.0, 3500.0)?,
            });
        }
        let (initial_porosity, rate, grain_density) =
            match label(layer, "lithology")? {
                "sandstone" => (0.49, 0.00027, 2650.0),
                "shale" => (0.63, 0.00051, 2720.0),
                _ => return Err(
                    "Supply a cited compaction law for lithologies other than sandstone or shale."
                        .into(),
                ),
            };
        Ok(Self {
            initial_porosity,
            rate,
            grain_density,
        })
    }

    fn solid(self, top: f64, thickness: f64) -> f64 {
        thickness
            + self.initial_porosity * exp(-self.rate * top) * exp_m1(-self.rate * thickness)
                / self.rate
    }

    fn expand(self, top: f64, grains: f64) -> f64 {
        bisect(grains, grains / (1.0 - self.initial_porosity), |h| {
            self.solid(top, h) - grains
        })
    }
}

struct Layer<'a> {
    id: &'a str,
    lithology: Lithology,
    top_age: f64,
    water_depth: f64,
    water_error: f64,
    sea_level: f64,
    grains: f64,
}

const EASY_RO: &str = "https://doi.org/10.1306/0c9b251f-1710-11d7-8645000102c1865d";
pub(crate) const MATURITY: &str = "palikoi-easy-ro-history/1";

fn reflectance(history: &[(f64, f64)], gauss: bool) -> f64 {
    // Easy%Ro 20-reaction model, activation energies 34 to 72 kcal/mol.
    let weights = [
        0.03, 0.03, 0.04, 0.04, 0.05, 0.05, 0.06, 0.04, 0.04, 0.07, 0.06, 0.06, 0.06, 0.05, 0.05,
        0.04, 0.03, 0.02, 0.02, 0.01,
    ];
    let mut exposure = [0.0; 20];
    for pair in history.windows(2) {
        let (old_age, low) = pair[0];
        let (young_age, high) = pair[1];
        let n = ((high - low).abs().ceil() as usize).max(16);
        let interval = (old_age - young_age) * SECONDS_PER_MYR / n as f64;
        for i in 0..n {
            let midpoint = i as f64 + 0.5;
            let offset = 0.5 / 3.0_f64.sqrt();
            let nodes: &[(f64, f64)] = if gauss {
                &[(midpoint - offset, 0.5), (midpoint + offset, 0.5)]
            } else {
                &[(midpoint, 1.0)]
            };
            for &(node, weight) in nodes {
                let temperature = low + (high - low) * (node / n as f64) + 273.15;
                for (j, amount) in exposure.iter_mut().enumerate() {
                    let energy = 4184.0 * (34.0 + 2.0 * j as f64);
                    *amount += 1e13
                        * (weight * interval)
                        * exp(-energy / (8.31446261815324 * temperature));
                }
            }
        }
    }
    let conversion = weights
        .into_iter()
        .zip(exposure)
        .map(|(f, integral)| -f * exp_m1(-integral))
        .sum::<f64>();
    exp(-1.6 + 3.7 * conversion)
}

pub(crate) fn maturity(request: &Value) -> Result<Value, String> {
    fields(request, "maturity thermal history", &["source", "history"])?;
    label(request, "source")?;
    let mut history = Vec::new();
    for row in list(field(request, "history")?, "maturity thermal knots", 2, 512)? {
        fields(
            row,
            "maturity thermal knot",
            &["elapsed_myr", "temperature_c"],
        )?;
        let elapsed = bounded(row, "elapsed_myr", 0.0, 4600.0)?;
        if history.last().is_some_and(|&(prior, _)| -elapsed >= prior) {
            return Err("Maturity history elapsed times must strictly increase.".into());
        }
        history.push((-elapsed, bounded(row, "temperature_c", -50.0, 600.0)?));
    }
    let ro = reflectance(&history, true);
    Ok(receipt(MATURITY, request, Value::object([
        ("easy_ro_percent", ro.into()),
        ("within_empirical_range", Value::Bool((0.3..=4.5).contains(&ro))),
        ("citation_url", EASY_RO.into()),
        ("integration", "Two-point Gauss–Legendre integration of twenty Arrhenius reactions along a piecewise-linear thermal history.".into()),
    ])))
}

fn load_compliance(profile: &Value, density_contrast: f64) -> Result<f64, String> {
    fields(
        profile,
        "flexural backstripping profile",
        &[
            "source",
            "spacing_m",
            "elastic_thickness_m",
            "young_modulus_pa",
            "poisson_ratio",
            "relative_sediment_load",
            "borehole_cell",
        ],
    )?;
    let shape = list(
        field(profile, "relative_sediment_load")?,
        "relative sediment load",
        4,
        2048,
    )?;
    let at = crate::research::count(profile, "borehole_cell", 0, shape.len() - 1)?;
    if shape[at].number() != Some(1.0)
        || shape
            .iter()
            .any(|x| !x.number().is_some_and(|n| (0.0..=100.0).contains(&n)))
    {
        return Err(
            "Use nonnegative load ratios up to 100 with a ratio of 1 at the borehole.".into(),
        );
    }
    let mut request = [
        "source",
        "spacing_m",
        "elastic_thickness_m",
        "young_modulus_pa",
        "poisson_ratio",
    ]
    .into_iter()
    .map(|key| Ok((key, field(profile, key)?.clone())))
    .collect::<Result<Vec<_>, String>>()?;
    request.push(("load_pa", Value::Array(shape.to_vec())));
    request.push(("density_contrast_kg_m3", density_contrast.into()));
    let calculated = crate::geomorphology::flexure(&Value::object(request))?;
    let values = list(
        field(field(&calculated, "result")?, "deflection_down_positive_m")?,
        "unit-load deflection",
        shape.len(),
        shape.len(),
    )?;
    values[at]
        .number()
        .ok_or_else(|| "Missing flexural compliance at the borehole.".into())
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    request.get("transient_thermal").is_some()
}

struct Transient {
    column: Column,
    profile: Vec<f64>,
    max_step: f64,
    evidence: Value,
    previous: (f64, f64),
    steps: usize,
}

impl Transient {
    fn read(input: &Value, start_age: f64, installed: &[&Pack]) -> Result<Self, String> {
        fields(
            input,
            "transient basin column",
            &[
                "source",
                "heat_flow_observations",
                "record_id",
                "surface_temperature_c",
                "conductivity_w_m_k",
                "volumetric_heat_capacity_j_m3_k",
                "depth_km",
                "cells",
                "maximum_step_myr",
            ],
        )?;
        let surface = bounded(input, "surface_temperature_c", -10.0, 75.0)?;
        let conductivity = bounded(input, "conductivity_w_m_k", 0.5, 8.0)?;
        let depth = bounded(input, "depth_km", 10.0, 150.0)?;
        let evidence = study::analyze(
            field(input, "heat_flow_observations")?,
            &Value::object([
                ("analysis", "conductive-profile".into()),
                ("record_id", label(input, "record_id")?.into()),
                ("conductivity_w_m_k", conductivity.into()),
                ("surface_temperature_c", surface.into()),
                ("depths_m", Value::Array(vec![(depth * 1000.0).into()])),
                ("source", label(input, "source")?.into()),
            ]),
            installed,
        )?;
        let gradient = number(field(&evidence, "result")?, "gradient_k_per_km")?;
        let column = Column::read(
            &Value::object([
                ("source", field(input, "source")?.clone()),
                ("depth_km", depth.into()),
                ("cells", field(input, "cells")?.clone()),
                ("conductivity_w_m_k", conductivity.into()),
                (
                    "volumetric_heat_capacity_j_m3_k",
                    field(input, "volumetric_heat_capacity_j_m3_k")?.clone(),
                ),
                ("surface_temperature_c", surface.into()),
                ("base_temperature_c", (surface + depth * gradient).into()),
                ("surface_heat_production_uw_m3", 0.0.into()),
                ("heat_production_scale_km", 1.0.into()),
            ]),
            ScalarMath::Portable,
        )?;
        let profile = column.initial_profile();
        Ok(Self {
            column,
            profile,
            max_step: bounded(input, "maximum_step_myr", 0.001, 5.0)?,
            evidence,
            previous: (start_age, 0.0),
            steps: 0,
        })
    }

    fn advance(
        &mut self,
        age: f64,
        depth: f64,
        history: &mut Vec<(f64, f64)>,
    ) -> Result<f64, String> {
        if depth > self.column.depth_km() {
            return Err("Keep decompacted burial above the bottom of the thermal column.".into());
        }
        let duration = self.previous.0 - age;
        let distance = depth - self.previous.1;
        let velocity = distance / duration;
        let steps = (duration / self.max_step).ceil() as usize;
        self.steps = self.steps.saturating_add(steps);
        if steps == 0 || self.steps > 20_000 {
            return Err("Use positive age intervals and at most 20,000 thermal steps.".into());
        }
        for i in 1..=steps {
            let fraction = i as f64 / steps as f64;
            self.column
                .step(&mut self.profile, duration / steps as f64, velocity);
            history.push((
                if i == steps {
                    age
                } else {
                    self.previous.0 - fraction * duration
                },
                self.column
                    .sample(&self.profile, self.previous.1 + distance * fraction),
            ));
        }
        self.previous = (age, depth);
        Ok(history.last().expect("thermal steps").1)
    }
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "basin backstripping",
        &[
            "source",
            "layers",
            "water_density_kg_m3",
            "mantle_density_kg_m3",
            "conductive_geotherm",
            "transient_thermal",
            "flexure_profile",
        ],
    )?;
    label(request, "source")?;
    let water = bounded(request, "water_density_kg_m3", 950.0, 1400.0)?;
    let mantle = bounded(request, "mantle_density_kg_m3", 2600.0, 4000.0)?;
    let compliance = request
        .get("flexure_profile")
        .map(|profile| load_compliance(profile, mantle - water))
        .transpose()?;
    let mut layers = Vec::new();
    let mut previous_depth = 0.0;
    let mut previous_age = 0.0;
    let mut ids = std::collections::BTreeSet::new();
    for row in list(field(request, "layers")?, "stratigraphic layers", 1, 256)? {
        fields(
            row,
            "stratigraphic layer",
            &[
                "id",
                "depth_top_m",
                "depth_bottom_m",
                "age_top_ma",
                "age_bottom_ma",
                "lithology",
                "compaction",
                "paleowater_depth_m",
                "paleowater_uncertainty_m",
                "eustatic_sea_level_m",
            ],
        )?;
        let id = label(row, "id")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate stratigraphic interval {id}."));
        }
        let top = bounded(row, "depth_top_m", 0.0, 40_000.0)?;
        let bottom = bounded(row, "depth_bottom_m", top, 40_000.0)?;
        let age_top = bounded(row, "age_top_ma", previous_age, 4600.0)?;
        let age_bottom = bounded(row, "age_bottom_ma", age_top, 4600.0)?;
        if (top - previous_depth).abs() > 1e-8 || bottom - top < 1e-6 || age_bottom <= age_top {
            return Err(
                "Use contiguous positive-thickness layers with coherent young-to-old age bounds."
                    .into(),
            );
        }
        let lithology = Lithology::read(row)?;
        let grains = lithology.solid(top, bottom - top);
        layers.push(Layer {
            id,
            lithology,
            grains,
            top_age: age_top,
            water_depth: bounded(row, "paleowater_depth_m", 0.0, 12_000.0)?,
            water_error: bounded(row, "paleowater_uncertainty_m", 0.0, 12_000.0)?,
            sea_level: bounded(row, "eustatic_sea_level_m", -4000.0, 4000.0)?,
        });
        previous_depth = bottom;
        previous_age = age_bottom;
    }
    let geotherm = request
        .get("conductive_geotherm")
        .map(|g| -> Result<_, String> {
            fields(
                g,
                "basal maturity geotherm",
                &[
                    "surface_temperature_c",
                    "surface_heat_flow_mw_m2",
                    "conductivity_w_m_k",
                    "source",
                ],
            )?;
            label(g, "source")?;
            let surface = bounded(g, "surface_temperature_c", -10.0, 75.0)?;
            let flux = bounded(g, "surface_heat_flow_mw_m2", 0.0, 300.0)? / 1000.0;
            let conductivity = bounded(g, "conductivity_w_m_k", 0.5, 10.0)?;
            Ok((surface, flux / conductivity))
        })
        .transpose()?;
    let mut transient = request
        .get("transient_thermal")
        .map(|setup| Transient::read(setup, previous_age, installed))
        .transpose()?;
    if transient.is_some() && geotherm.is_some() {
        return Err("Select one thermal history for basin maturation.".into());
    }
    let mut temperatures =
        geotherm.map_or_else(Vec::new, |(surface, _)| vec![(previous_age, surface)]);
    if let Some(model) = &transient {
        temperatures.push((previous_age, model.profile[0]));
    }
    let mut frames = Vec::new();
    let mut maximum_residual = 0.0_f64;
    for k in (0..layers.len()).rev() {
        let scenario = &layers[k];
        let mut burial = 0.0;
        let mut load = 0.0;
        let mut intervals = Vec::new();
        for layer in &layers[k..] {
            let thickness = layer.lithology.expand(burial, layer.grains);
            let residual = layer.lithology.solid(burial, thickness) - layer.grains;
            maximum_residual = maximum_residual.max(residual.abs());
            load += layer.grains * (layer.lithology.grain_density - water);
            intervals.push(Value::object([
                ("layer", layer.id.into()),
                ("decompacted_top_m", burial.into()),
                ("decompacted_thickness_m", thickness.into()),
                ("solid_thickness_m", layer.grains.into()),
                ("solid_volume_residual_m", residual.into()),
            ]));
            burial += thickness;
        }
        let unloaded =
            burial - load / (mantle - water) - scenario.sea_level * mantle / (mantle - water);
        let tectonic = unloaded + scenario.water_depth;
        let flexural = compliance.map(|unit_load| {
            let eustatic = scenario.sea_level * mantle / (mantle - water);
            burial - load * 9.80665 * unit_load - eustatic + scenario.water_depth
        });
        let temperature = if let Some(model) = &mut transient {
            Some(model.advance(scenario.top_age, burial / 1000.0, &mut temperatures)?)
        } else {
            geotherm.map(|(surface, gradient)| {
                let temperature = surface + gradient * burial;
                temperatures.push((scenario.top_age, temperature));
                temperature
            })
        };
        frames.push(Value::object([
            ("age_ma", scenario.top_age.into()),
            ("sediment_thickness_m", burial.into()),
            (
                "total_subsidence_m",
                (burial + scenario.water_depth - scenario.sea_level).into(),
            ),
            ("airy_tectonic_subsidence_m", tectonic.into()),
            (
                "flexural_tectonic_subsidence_m",
                flexural.map_or(Value::Null, Value::from),
            ),
            (
                "paleowater_depth_bracket_m",
                Value::Array(
                    [
                        (unloaded + (scenario.water_depth - scenario.water_error).max(0.0)).into(),
                        (tectonic + scenario.water_error).into(),
                    ]
                    .to_vec(),
                ),
            ),
            (
                "basal_temperature_c",
                temperature.map_or(Value::Null, Value::from),
            ),
            ("intervals", Value::Array(intervals)),
        ]));
    }
    let maturity = if temperatures.is_empty() {
        Value::Null
    } else {
        let max = temperatures
            .iter()
            .map(|entry| entry.1)
            .fold(-10.0, f64::max);
        if max > 600.0 {
            return Err(
                "Basal temperatures exceed the supported maturity calculation bracket.".into(),
            );
        }
        let ro = reflectance(&temperatures, transient.is_some());
        let mut maturity = vec![
            ("easy_ro_percent", ro.into()),
            (
                "within_empirical_range",
                Value::Bool((0.3..=4.5).contains(&ro)),
            ),
            (
                "thermometry",
                if transient.is_some() {
                    "Transient conductive and advective column with recent measured heat flow setting the initial geotherm and constant temperature boundaries."
                } else {
                    "Steady uniform thermal conductivity applied to the decompacted basal history."
                }.into(),
            ),
            (
                "citation_url",
                EASY_RO.into(),
            ),
        ];
        if let Some(model) = transient {
            maturity.extend([
                ("thermal_model", model.column.method().into()),
                ("thermal_steps", (model.steps as f64).into()),
                ("heat_flow_evidence", model.evidence),
            ]);
        }
        Value::object(maturity)
    };
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("maximum_solid_volume_residual_m", maximum_residual.into()),
            ("frames", Value::Array(frames)),
            ("basal_maturity", maturity),
            (
                "compaction_reference",
                "https://doi.org/10.1029/JB085iB07p03711".into(),
            ),
            (
                "backstripping_reference",
                "https://doi.org/10.1016/0012-821X(78)90036-5".into(),
            ),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_preserves_grain_thickness() {
        let rock = Lithology {
            initial_porosity: 0.63,
            rate: 0.00051,
            grain_density: 2720.0,
        };
        let solid = rock.solid(3500.0, 1700.0);
        let thickness = rock.expand(300.0, solid);
        assert!((rock.solid(300.0, thickness) - solid).abs() < 5e-13);
        assert!(thickness > 1700.0);
        // Analytic first-order progress for each reaction over a 60 °C isotherm.
        assert!(
            (reflectance(&[(1.0, 60.0), (0.0, 60.0)], false) - 0.336_370_524_913_472_75).abs()
                < 1e-12
        );
    }

    #[test]
    fn heating_ramps_match_independent_arrhenius_quadrature() {
        // Sweeney and Burnham's slow and fast rates. Reference values use
        // independent adaptive quadrature of each reaction between 25 and 275 °C.
        let controls = [
            (0.1, 4.570_428_703_388_506),
            (365.25e6 / 7.0, 0.797_792_279_187_83),
        ];
        for (rate, reference) in controls {
            let computed = reflectance(&[(0.0, 25.0), (-250.0 / rate, 275.0)], true);
            assert!(
                (computed - reference).abs() < 5e-9,
                "{computed} vs {reference}"
            );
        }
    }

    #[test]
    fn uniformly_loaded_flexural_profile_reduces_to_local_airy_correction() {
        let request = crate::json::parse(
            r#"{
                "source":"Synthetic uniform load","spacing_m":5000,
                "relative_sediment_load":[1,1,1,1,1,1,1,1],"borehole_cell":4,
                "elastic_thickness_m":20000,"young_modulus_pa":7e10,"poisson_ratio":0.25
            }"#,
        )
        .unwrap();
        let density = 2300.0;
        let uniform = load_compliance(&request, density).unwrap();
        assert!((uniform - 1.0 / (9.80665 * density)).abs() < 1e-15);
    }
}
