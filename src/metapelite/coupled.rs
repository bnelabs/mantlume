//! Follow a mapped whole-rock assay through a thermal column and phase extraction.

mod energetics;

use super::{
    Bulk, Calibration, Composition, METHOD_FIELD, OXYGEN, Point, model, report_oxides,
    report_phases, solver,
};
use crate::aluminosilicate::REFERENCE_PRESSURE_GPA;
use crate::data::Body;
use crate::experiment::{
    field, fields, label, list, locate, mapped_formation, observations_with_math,
};
use crate::json::Value;
use crate::metamorphic::GRAVITY_M_S2;
use crate::packs::Pack;
use crate::scalar_math::ScalarMath;
use crate::thermal::{Column, HeatBudget, bounded};
use energetics::{EquilibriumFrame, Feedback, Removal};

pub(crate) const FORMAT: &str = "mantlume-coupled-transect/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-coupled-transect-result/1";
pub(crate) const ENERGETIC_MODEL: &str = energetics::MODEL;
#[cfg(target_os = "macos")]
pub(crate) const PROJECT_EXAMPLE: &str =
    include_str!("../../examples/whetstone-g2-coupled-setup.json");
const MAX_FRAMES: usize = 1001;
const MAX_THERMAL_STEPS: usize = 50_000;
const STATION_TOLERANCE_DEGREES: f64 = 0.0001;

struct Knot<'a> {
    name: &'a str,
    time: f64,
    depth: f64,
}

struct History<'a> {
    knots: Vec<Knot<'a>>,
    start_age: f64,
    max_heat_step: f64,
    max_equilibrium_step: f64,
}

impl<'a> History<'a> {
    fn read(history: &'a Value, depth: f64) -> Result<Self, String> {
        fields(
            history,
            "burial history",
            &[
                "source",
                "initial_age_ma",
                "knots",
                "maximum_thermal_step_myr",
                "maximum_equilibrium_step_myr",
            ],
        )?;
        label(history, "source")?;
        let start_age = bounded(history, "initial_age_ma", 0.001, 4600.0)?;
        let max_heat_step = bounded(history, "maximum_thermal_step_myr", 0.001, 5.0)?;
        let max_equilibrium_step = bounded(history, "maximum_equilibrium_step_myr", 0.01, 10.0)?;
        let mut knots: Vec<Knot<'_>> = Vec::new();
        for knot in list(field(history, "knots")?, "burial knots", 2, 24)? {
            fields(knot, "burial knot", &["name", "elapsed_myr", "depth_km"])?;
            let time = bounded(knot, "elapsed_myr", 0.0, start_age)?;
            let z = bounded(knot, "depth_km", 0.0, depth)?;
            if knots
                .last()
                .map_or(time != 0.0, |start| time - start.time < 0.01)
            {
                return Err(
                    "Start burial at 0 Myr and separate consecutive knots by at least 0.01 Myr."
                        .into(),
                );
            }
            if let Some(previous) = knots.last()
                && ((z - previous.depth) / (time - previous.time)).abs() > 20.0
            {
                return Err("Burial and exhumation are limited to 20 km/Myr.".into());
            }
            knots.push(Knot {
                name: label(knot, "name")?,
                time,
                depth: z,
            });
        }
        let (samples, steps) = knots.windows(2).fold((1, 0), |(samples, steps), pair| {
            let duration = pair[1].time - pair[0].time;
            let count = (duration / max_equilibrium_step).ceil() as usize;
            (
                samples + count,
                steps + count * (duration / count as f64 / max_heat_step).ceil() as usize,
            )
        });
        if samples > MAX_FRAMES || steps > MAX_THERMAL_STEPS {
            return Err(format!(
                "Use at most {MAX_FRAMES} equilibrium frames and {MAX_THERMAL_STEPS} thermal steps."
            ));
        }
        Ok(Self {
            knots,
            start_age,
            max_heat_step,
            max_equilibrium_step,
        })
    }
}

struct Overburden {
    zones: Vec<(f64, f64)>,
}

impl Overburden {
    fn read(pressure: &Value, depth: f64) -> Result<Self, String> {
        fields(pressure, "overburden", &["source", "layers"])?;
        label(pressure, "source")?;
        let mut last = 0.0;
        let mut zones = Vec::new();
        for layer in list(field(pressure, "layers")?, "overburden layers", 1, 16)? {
            fields(layer, "overburden layer", &["base_km", "density_kg_m3"])?;
            let base = bounded(layer, "base_km", 0.0, depth)?;
            if base <= last {
                return Err("Overburden layer bases must increase with depth.".into());
            }
            zones.push((base, bounded(layer, "density_kg_m3", 1500.0, 5000.0)?));
            last = base;
        }
        if last != depth {
            return Err("End the overburden layering at the thermal column base.".into());
        }
        Ok(Self { zones })
    }

    fn pressure(&self, depth: f64) -> f64 {
        let mut top = 0.0;
        let mut mass_per_square_metre = 0.0;
        for &(base, density) in &self.zones {
            let thickness_km = (depth.min(base) - top).max(0.0);
            mass_per_square_metre += 1000.0 * thickness_km * density;
            top = base;
        }
        REFERENCE_PRESSURE_GPA + mass_per_square_metre * GRAVITY_M_S2 * 1e-9
    }
}

struct Escape {
    fluid: f64,
    melt: f64,
}

impl Escape {
    fn read(extraction: &Value) -> Result<Self, String> {
        fields(
            extraction,
            "phase extraction",
            &["source", "fluid_rate_per_myr", "melt_rate_per_myr"],
        )?;
        label(extraction, "source")?;
        Ok(Self {
            fluid: bounded(extraction, "fluid_rate_per_myr", 0.0, 100.0)?,
            melt: bounded(extraction, "melt_rate_per_myr", 0.0, 100.0)?,
        })
    }

    fn removal(&self, elapsed_myr: f64, math: ScalarMath) -> Removal {
        Removal {
            fluid: -math.exp_m1(-self.fluid * elapsed_myr),
            melt: -math.exp_m1(-self.melt * elapsed_myr),
            garnet: 0.0,
        }
    }
}

struct Inventory {
    initial: Composition,
    retained: Composition,
    fluid: Composition,
    melt: Composition,
    cores: Composition,
}

impl Inventory {
    fn new(initial: Composition) -> Self {
        Self {
            initial,
            retained: initial,
            fluid: Composition::default(),
            melt: Composition::default(),
            cores: Composition::default(),
        }
    }

    fn extract(
        &mut self,
        phases: &[solver::Amount],
        removal: Removal,
    ) -> Result<(Composition, Composition), String> {
        let mass = self.retained.iter().sum::<f64>();
        let mut fluid = Composition::default();
        let mut melt = Composition::default();
        for phase in phases {
            let (removed, fraction) = match phase.code.as_str() {
                "H2O" => (&mut fluid, removal.fluid),
                "liq" => (&mut melt, removal.melt),
                _ => continue,
            };
            let amount = fraction * mass;
            for (removed, fraction) in removed.iter_mut().zip(phase.component_mass) {
                *removed += fraction * amount;
            }
        }
        for i in 0..self.retained.len() {
            self.retained[i] -= fluid[i] + melt[i];
            self.fluid[i] += fluid[i];
            self.melt[i] += melt[i];
            if !self.retained[i].is_finite() || (i != OXYGEN && self.retained[i] < 0.0) {
                return Err(
                    "Extraction exceeded the retained inventory of a modeled component.".into(),
                );
            }
        }
        Ok((fluid, melt))
    }

    fn residual(&self, include_cores: bool) -> Composition {
        std::array::from_fn(|i| {
            let residual = self.initial[i] - self.retained[i] - self.fluid[i] - self.melt[i];
            if include_cores {
                residual - self.cores[i]
            } else {
                residual
            }
        })
    }

    fn report(&self, include_cores: bool) -> Value {
        let mut fields = vec![
            ("units", "kg per initial kg modeled wet bulk".into()),
            ("initial", report_oxides(&self.initial, 1.0)),
            ("retained", report_oxides(&self.retained, 1.0)),
            ("extracted_fluid", report_oxides(&self.fluid, 1.0)),
            ("extracted_melt", report_oxides(&self.melt, 1.0)),
            (
                "residual",
                report_oxides(&self.residual(include_cores), 1.0),
            ),
            (
                "total_retained_kg",
                self.retained.iter().sum::<f64>().into(),
            ),
            (
                "total_extracted_fluid_kg",
                self.fluid.iter().sum::<f64>().into(),
            ),
            (
                "total_extracted_melt_kg",
                self.melt.iter().sum::<f64>().into(),
            ),
        ];
        if include_cores {
            fields.extend([
                (
                    "sequestered_core_kg_per_initial_kg",
                    report_oxides(&self.cores, 1.0),
                ),
                (
                    "total_sequestered_core_kg",
                    self.cores.iter().sum::<f64>().into(),
                ),
            ]);
        }
        Value::object(fields)
    }
}

struct ThermalPoint<'a> {
    time: f64,
    depth: f64,
    temperature: f64,
    velocity: f64,
    waypoint: Option<&'a str>,
}

fn trajectory<'a>(
    column: &Column,
    history: &History<'a>,
    track_heat: bool,
    mut visit: impl FnMut(ThermalPoint<'a>, &mut [f64], Option<HeatBudget>) -> Result<(), String>,
) -> Result<(), String> {
    let mut temperatures = column.initial_profile();
    let first = &history.knots[0];
    let initial = ThermalPoint {
        time: 0.0,
        depth: first.depth,
        temperature: column.sample(&temperatures, first.depth),
        velocity: 0.0,
        waypoint: Some(first.name),
    };
    let initial_budget = track_heat.then(|| column.heat_budget(&temperatures));
    visit(initial, &mut temperatures, initial_budget)?;
    for pair in history.knots.windows(2) {
        let start = &pair[0];
        let end = &pair[1];
        let duration = end.time - start.time;
        let steps = (duration / history.max_equilibrium_step).ceil() as usize;
        let velocity = (end.depth - start.depth) / duration;
        let dt = duration / steps as f64;
        let substeps = (dt / history.max_heat_step).ceil() as usize;
        for step in 1..=steps {
            let mut budget = track_heat.then(|| column.heat_budget(&temperatures));
            for _ in 0..substeps {
                if let Some(budget) = &mut budget {
                    column.step_with_budget(
                        &mut temperatures,
                        dt / substeps as f64,
                        velocity,
                        budget,
                    );
                } else {
                    column.step(&mut temperatures, dt / substeps as f64, velocity);
                }
            }
            let final_step = step == steps;
            let time = if final_step {
                end.time
            } else {
                start.time + step as f64 * dt
            };
            let depth = if final_step {
                end.depth
            } else {
                start.depth + velocity * (time - start.time)
            };
            let point = ThermalPoint {
                time,
                depth,
                temperature: column.sample(&temperatures, depth),
                velocity,
                waypoint: final_step.then_some(end.name),
            };
            visit(point, &mut temperatures, budget)?;
        }
    }
    Ok(())
}

fn check_transect(
    transect: &Value,
    assay: &Value,
    site: crate::experiment::Coordinate,
) -> Result<(), String> {
    fields(transect, "transect", &["name", "source", "stations"])?;
    label(transect, "name")?;
    label(transect, "source")?;
    let id = label(assay, "id")?;
    let mut found = false;
    for station in list(field(transect, "stations")?, "transect stations", 2, 40)? {
        fields(station, "transect station", &["field_id", "position"])?;
        let position = locate(field(station, "position")?)?;
        if label(station, "field_id")? == id
            && (position.lat - site.lat).abs() <= STATION_TOLERANCE_DEGREES
            && (position.lon - site.lon).abs() <= STATION_TOLERANCE_DEGREES
        {
            found = true;
        }
    }
    if found {
        Ok(())
    } else {
        Err("The selected assay and position must be a station on the documented transect.".into())
    }
}

pub(crate) fn run(request: &Value, installed: &[&Pack], math: ScalarMath) -> Result<Value, String> {
    fields(
        request,
        "coupled transect",
        &[
            "format",
            "bulk",
            "conditions",
            "site",
            "formation",
            "evidence",
            "transect",
            "burial_history",
            "overburden",
            "thermal_column",
            "extraction",
            "coupled_model",
            "thermal_coupling",
            "fractionation",
            METHOD_FIELD,
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use coupled transect format {FORMAT}."));
    }
    let mut feedback = Feedback::read(request, math)?;
    let energetic = feedback.is_some();
    let assay = field(request, "bulk")?;
    let bulk = Bulk::read(assay, field(request, "conditions")?)?;
    let column = Column::read(field(request, "thermal_column")?, math)?;
    let depth = column.depth_km();
    let history = History::read(field(request, "burial_history")?, depth)?;
    let overburden = Overburden::read(field(request, "overburden")?, depth)?;
    let escape = Escape::read(field(request, "extraction")?)?;
    let transect = field(request, "transect")?;
    let site = locate(field(request, "site")?)?;
    check_transect(transect, assay, site)?;
    let formation = mapped_formation(field(request, "formation")?, site, installed)?;
    let evidence = observations_with_math(request, installed, Body::Earth, math)?;
    let calibration = Calibration::get()?;
    let mut frames = Vec::new();
    let mut inventory = Inventory::new(bulk.fractions);
    let mut previous_time = 0.0;
    let mut notices = 0;
    let mut balance: f64 = 0.0;
    let mut heat_residual_j_m2: f64 = 0.0;
    let mut heat_residual_c: f64 = 0.0;
    trajectory(&column, &history, energetic, |point, profile, budget| {
        let time = point.time;
        let temperature = point.temperature;
        let pressure = overburden.pressure(point.depth);
        let mass_before = inventory.retained.iter().sum::<f64>();
        if mass_before <= 1e-8 {
            return Err(format!(
                "At {time:.4} Myr there is no retained parcel to equilibrate."
            ));
        }
        let normalized = inventory.retained.map(|amount| amount / mass_before);
        let solve = if feedback.as_ref().is_some_and(Feedback::needs_populations) {
            solver::solve_with_populations
        } else {
            solver::solve
        };
        let solution =
            solve(calibration, pressure, temperature, &normalized, math).map_err(|error| {
                format!("At {time:.4} Myr, {pressure:.4} GPa and {temperature:.2} °C. {error}")
            })?;
        let removal_math = if energetic { math } else { ScalarMath::Legacy };
        let removal = escape.removal(time - previous_time, removal_math);
        let (fluid, melt) = inventory.extract(&solution.phases, removal)?;
        let energetics = if let (Some(feedback), Some(budget)) = (&mut feedback, budget) {
            let mut condition = EquilibriumFrame {
                condition: Point {
                    pressure_gpa: pressure,
                    temperature_c: temperature,
                },
                solution: &solution,
                matrix_kg_before: mass_before,
                removal,
            };
            let core = feedback.isolate_garnet(&mut inventory, &mut condition)?;
            let heat = feedback.energy_sources(calibration, &condition)?;
            column.deposit_heat(profile, point.depth, heat.total());
            let (storage, residual, residual_c) =
                column.close_heat_budget(profile, &budget, heat.total());
            heat_residual_j_m2 = heat_residual_j_m2.max(residual.abs());
            heat_residual_c = heat_residual_c.max(residual_c.abs());
            Some([
                ("garnet_core_isolated_this_step", report_oxides(&core, 1.0)),
                (
                    "energy",
                    Value::object([
                        ("conductive_j_m2", budget.conductive_j_m2.into()),
                        ("advective_j_m2", budget.advective_j_m2.into()),
                        ("radiogenic_j_m2", budget.radiogenic_j_m2.into()),
                        ("reaction_j_m2", heat.reaction_j_m2.into()),
                        ("extracted_fluid_j_m2", heat.fluid_j_m2.into()),
                        ("extracted_melt_j_m2", heat.melt_j_m2.into()),
                        ("column_storage_change_j_m2", storage.into()),
                        ("residual_j_m2", residual.into()),
                        ("residual_c_equivalent", residual_c.into()),
                        (
                            "parcel_temperature_after_source_c",
                            column.sample(profile, point.depth).into(),
                        ),
                    ]),
                ),
            ])
        } else {
            None
        };
        let error = inventory
            .residual(energetic)
            .into_iter()
            .map(f64::abs)
            .fold(0.0, f64::max);
        balance = balance.max(error);
        if energetic {
            let total = [
                &inventory.retained,
                &inventory.cores,
                &inventory.fluid,
                &inventory.melt,
            ]
            .into_iter()
            .flatten()
            .sum::<f64>();
            if error >= 1e-13 || (total - 1.0).abs() >= 1e-13 {
                return Err(format!(
                    "At {time:.4} Myr the energetic parcel failed its oxide or total mass ledger."
                ));
            }
        }
        notices += usize::from(solution.refinement_limit);
        let codes = Value::Array(
            solution
                .phases
                .iter()
                .map(|phase| phase.code.as_str().into())
                .collect(),
        );
        let mut frame = vec![
            ("elapsed_myr", time.into()),
            ("age_ma", (history.start_age - time).into()),
            ("depth_km", point.depth.into()),
            ("vertical_velocity_km_myr", point.velocity.into()),
            ("temperature_c", temperature.into()),
            ("pressure_gpa", pressure.into()),
            ("waypoint", point.waypoint.map_or(Value::Null, Value::from)),
            (
                "assembled_bulk_wt_percent",
                report_oxides(&normalized, 100.0),
            ),
            ("bulk_kg_before_extraction", mass_before.into()),
            (
                "equilibrium",
                if solution.refinement_limit {
                    "search-limit"
                } else {
                    "solved"
                }
                .into(),
            ),
            (
                "max_bulk_balance_residual_wt_percent",
                (100.0 * solution.balance_residual).into(),
            ),
            (
                "largest_tested_tangent_deficit_kj_per_kg_phase",
                solution.tangent_deficit.into(),
            ),
            ("assemblage", codes),
            ("phases", report_phases(solution.phases)),
            ("fluid_extracted_this_step", report_oxides(&fluid, 1.0)),
            ("melt_extracted_this_step", report_oxides(&melt, 1.0)),
            ("inventory_after_extraction", inventory.report(energetic)),
        ];
        frame.extend(energetics.into_iter().flatten());
        frames.push(Value::object(frame));
        previous_time = time;
        Ok(())
    })?;
    let coupled_model = if energetic {
        ENERGETIC_MODEL
    } else {
        match math {
            ScalarMath::Legacy => "burial-column-equilibrium-extraction/v1",
            ScalarMath::Portable => "burial-column-equilibrium-extraction/v2",
        }
    };
    let thermal_method = if energetic {
        energetics::THERMAL_METHOD
    } else {
        column.method()
    };
    let mut result = vec![
        ("format", RESULT_FORMAT.into()),
        ("model", coupled_model.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("equilibrium_model", model(math).into()),
        ("thermal_method", thermal_method.into()),
        ("phase_volume_method", super::VOLUME_METHOD.into()),
        ("gravity_m_s2", GRAVITY_M_S2.into()),
        ("surface_pressure_gpa", REFERENCE_PRESSURE_GPA.into()),
        ("thermodynamics", calibration.provenance.clone()),
        ("formation", formation),
        ("observations", evidence),
        ("transect", transect.clone()),
        ("bulk", assay.clone()),
        ("bulk_preparation", bulk.inputs),
        ("request", request.clone()),
        (
            "inventory_basis",
            "kg per initial kg modeled wet bulk".into(),
        ),
        (
            "phase_mass_basis",
            "mass of the retained parcel before this step's extraction".into(),
        ),
        ("maximum_inventory_residual_kg", balance.into()),
        ("search_limit_frames", (notices as f64).into()),
        ("final_inventory", inventory.report(energetic)),
        ("frames", Value::Array(frames)),
    ];
    if energetic {
        result.extend([
            (
                "phase_enthalpy_method",
                energetics::PHASE_ENTHALPY_METHOD.into(),
            ),
            ("calibration_sha256", calibration.sha256.as_str().into()),
            (
                "maximum_thermal_energy_residual_j_m2",
                heat_residual_j_m2.into(),
            ),
            (
                "maximum_thermal_energy_residual_c_equivalent",
                heat_residual_c.into(),
            ),
            ("thermal_energy_uncertainty", "unreported".into()),
        ]);
    }
    Ok(Value::object(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metapelite::thermo::synthetic_calibration;

    #[test]
    fn coupled_energy_and_prograde_garnet_isolation_close_the_synthetic_ledgers() {
        let calibration = synthetic_calibration();
        let request = crate::json::parse(r#"{
          "coupled_model":"burial-column-equilibrium-extraction/v3",
          "thermal_coupling":{"reaction_heat":true,"extraction_sink_temperature_c":420,
            "initial_parcel_kg_m2":10000,"source":"Synthetic unit test"},
          "fractionation":{"phases":["g"],"isolation_fraction":0.5,"mode":"prograde-growth-only"},
          "column":{"depth_km":48,"cells":48,"conductivity_w_m_k":2.65,
            "volumetric_heat_capacity_j_m3_k":2800000,"surface_temperature_c":15,
            "base_temperature_c":1015,"surface_heat_production_uw_m3":1,"heat_production_scale_km":18,
            "source":"Synthetic unit test"}
        }"#).unwrap();
        let math = ScalarMath::Portable;
        let column = Column::read(request.get("column").unwrap(), math).unwrap();
        let mut feedback = Feedback::read(&request, math).unwrap().unwrap();
        let mut profile = column.initial_profile();
        let mut bulk = Composition::default();
        bulk[0] = 0.625;
        bulk[1] = 0.25;
        bulk[10] = 0.125;
        let mut inventory = Inventory::new(bulk);
        for (index, temperature) in [620.0, 687.0, 655.0].into_iter().enumerate() {
            let mass = inventory.retained.iter().sum::<f64>();
            let condition = Point {
                pressure_gpa: 0.6,
                temperature_c: temperature,
            };
            let solution = solver::solve_with_populations(
                &calibration,
                condition.pressure_gpa,
                condition.temperature_c,
                &inventory.retained.map(|amount| amount / mass),
                math,
            )
            .unwrap();
            let mut frame = EquilibriumFrame {
                condition,
                solution: &solution,
                matrix_kg_before: mass,
                removal: if index == 0 {
                    Removal::default()
                } else {
                    Removal {
                        fluid: 0.2,
                        melt: 0.25,
                        garnet: 0.0,
                    }
                },
            };
            inventory.extract(&solution.phases, frame.removal).unwrap();
            let isolated = feedback.isolate_garnet(&mut inventory, &mut frame).unwrap();
            let heat = feedback.energy_sources(&calibration, &frame).unwrap();
            let mut budget = column.heat_budget(&profile);
            column.step_with_budget(&mut profile, 0.08, 0.3, &mut budget);
            column.deposit_heat(&mut profile, 24.0, heat.total());
            assert!(
                column
                    .close_heat_budget(&profile, &budget, heat.total())
                    .2
                    .abs()
                    < 1e-9
            );
            assert!(
                inventory
                    .residual(true)
                    .iter()
                    .all(|residual| residual.abs() < 1e-13)
            );
            let total: f64 = [
                &inventory.retained,
                &inventory.fluid,
                &inventory.melt,
                &inventory.cores,
            ]
            .into_iter()
            .flatten()
            .sum();
            assert!((total - 1.0).abs() < 1e-13);
            if index == 0 {
                assert_eq!(heat.total(), 0.0);
            }
            if index == 1 {
                let modeled_garnet = solution
                    .phases
                    .iter()
                    .find(|phase| phase.code == "g")
                    .unwrap();
                assert!(
                    (isolated.iter().sum::<f64>() - modeled_garnet.fraction * mass * 0.5).abs()
                        < 1e-13
                );
                assert!(
                    heat.reaction_j_m2 < 0.0,
                    "garnet growth is endothermic in this calibration"
                );
                assert!(heat.fluid_j_m2 < 0.0 && heat.melt_j_m2 < 0.0);
            } else {
                assert_eq!(isolated, Composition::default());
            }
        }
        assert!(inventory.cores[0] > 0.0 && inventory.cores[1] > 0.0);
    }

    #[test]
    fn synthetic_coupled_inventory_tracks_each_phase_and_closes_after_reequilibration() {
        let calibration = synthetic_calibration();
        let mut bulk = Composition::default();
        bulk[0] = 0.625;
        bulk[1] = 0.25;
        bulk[10] = 0.125;
        let mut inventory = Inventory::new(bulk);
        let escape = Escape {
            fluid: std::f64::consts::LN_2,
            melt: 2.0 * std::f64::consts::LN_2,
        };
        for (temperature, time, water_loss, silica_loss) in [
            (620.0, 0.0, 0.0, 0.0),
            (620.0, 1.0, 0.0625, 0.46875),
            (480.0, 1.0, 0.03125, 0.0),
        ] {
            let total = inventory.retained.iter().sum::<f64>();
            let normalized = inventory.retained.map(|amount| amount / total);
            let equilibrated = solver::solve(
                &calibration,
                0.6,
                temperature,
                &normalized,
                ScalarMath::Portable,
            )
            .unwrap();
            let removal = escape.removal(time, ScalarMath::Legacy);
            let (fluid, melt) = inventory.extract(&equilibrated.phases, removal).unwrap();
            assert!((fluid[10] - water_loss).abs() < 1e-12);
            assert!((melt[0] - silica_loss).abs() < 1e-12);
            assert!(
                inventory
                    .residual(false)
                    .iter()
                    .all(|residual| residual.abs() < 1e-12)
            );
        }
        for (oxide, expected) in [(0, 0.15625), (1, 0.25), (10, 0.03125)] {
            assert!((inventory.retained[oxide] - expected).abs() < 1e-12);
        }
        let report = inventory.report(false);
        assert_eq!(
            label(&report, "units"),
            Ok("kg per initial kg modeled wet bulk")
        );
        let sum = [
            "total_retained_kg",
            "total_extracted_fluid_kg",
            "total_extracted_melt_kg",
        ]
        .into_iter()
        .map(|key| crate::experiment::number(&report, key).unwrap())
        .sum::<f64>();
        assert!((sum - 1.0).abs() < 1e-12);
    }
}
