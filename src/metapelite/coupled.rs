//! Follow a mapped whole-rock assay through a thermal column and phase extraction.

use super::{
    Bulk, Calibration, Composition, METHOD_FIELD, OXYGEN, model, report_oxides, report_phases,
    solver,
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
use crate::thermal::{Column, bounded};

pub(crate) const FORMAT: &str = "mantlume-coupled-transect/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-coupled-transect-result/1";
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
}

struct Inventory {
    initial: Composition,
    retained: Composition,
    fluid: Composition,
    melt: Composition,
}

impl Inventory {
    fn new(initial: Composition) -> Self {
        Self {
            initial,
            retained: initial,
            fluid: Composition::default(),
            melt: Composition::default(),
        }
    }

    fn extract(
        &mut self,
        phases: &[solver::Amount],
        escape: &Escape,
        elapsed_myr: f64,
    ) -> Result<(Composition, Composition), String> {
        let mass = self.retained.iter().sum::<f64>();
        let mut fluid = Composition::default();
        let mut melt = Composition::default();
        for phase in phases {
            let (removed, rate) = match phase.code.as_str() {
                "H2O" => (&mut fluid, escape.fluid),
                "liq" => (&mut melt, escape.melt),
                _ => continue,
            };
            let amount = -(-rate * elapsed_myr).exp_m1() * mass;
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

    fn residual(&self) -> Composition {
        std::array::from_fn(|i| self.initial[i] - self.retained[i] - self.fluid[i] - self.melt[i])
    }

    fn report(&self) -> Value {
        Value::object([
            ("units", "kg per initial kg modeled wet bulk".into()),
            ("initial", report_oxides(&self.initial, 1.0)),
            ("retained", report_oxides(&self.retained, 1.0)),
            ("extracted_fluid", report_oxides(&self.fluid, 1.0)),
            ("extracted_melt", report_oxides(&self.melt, 1.0)),
            ("residual", report_oxides(&self.residual(), 1.0)),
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
        ])
    }
}

struct ThermalPoint<'a> {
    time: f64,
    depth: f64,
    temperature: f64,
    velocity: f64,
    waypoint: Option<&'a str>,
}

fn trajectory<'a>(column: &Column, history: &History<'a>) -> Vec<ThermalPoint<'a>> {
    let mut temperatures = column.initial_profile();
    let first = &history.knots[0];
    let mut frames = vec![ThermalPoint {
        time: 0.0,
        depth: first.depth,
        temperature: column.sample(&temperatures, first.depth),
        velocity: 0.0,
        waypoint: Some(first.name),
    }];
    for pair in history.knots.windows(2) {
        let start = &pair[0];
        let end = &pair[1];
        let duration = end.time - start.time;
        let steps = (duration / history.max_equilibrium_step).ceil() as usize;
        let velocity = (end.depth - start.depth) / duration;
        let dt = duration / steps as f64;
        let substeps = (dt / history.max_heat_step).ceil() as usize;
        for step in 1..=steps {
            for _ in 0..substeps {
                column.step(&mut temperatures, dt / substeps as f64, velocity);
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
            frames.push(ThermalPoint {
                time,
                depth,
                temperature: column.sample(&temperatures, depth),
                velocity,
                waypoint: final_step.then_some(end.name),
            });
        }
    }
    frames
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
            METHOD_FIELD,
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use coupled transect format {FORMAT}."));
    }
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
    let track = trajectory(&column, &history);
    let mut frames = Vec::with_capacity(track.len());
    let mut inventory = Inventory::new(bulk.fractions);
    let mut previous_time = 0.0;
    let mut notices = 0;
    let mut balance: f64 = 0.0;
    for point in track {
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
        let solution = solver::solve(calibration, pressure, temperature, &normalized, math)
            .map_err(|error| {
                format!("At {time:.4} Myr, {pressure:.4} GPa and {temperature:.2} °C. {error}")
            })?;
        let (fluid, melt) = inventory.extract(&solution.phases, &escape, time - previous_time)?;
        let error = inventory
            .residual()
            .into_iter()
            .map(f64::abs)
            .fold(0.0, f64::max);
        balance = balance.max(error);
        notices += usize::from(solution.refinement_limit);
        let codes = Value::Array(
            solution
                .phases
                .iter()
                .map(|phase| phase.code.as_str().into())
                .collect(),
        );
        frames.push(Value::object([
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
            ("inventory_after_extraction", inventory.report()),
        ]));
        previous_time = time;
    }
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        (
            "model",
            match math {
                ScalarMath::Legacy => "burial-column-equilibrium-extraction/v1",
                ScalarMath::Portable => "burial-column-equilibrium-extraction/v2",
            }
            .into(),
        ),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("equilibrium_model", model(math).into()),
        ("thermal_method", column.method().into()),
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
        ("final_inventory", inventory.report()),
        ("frames", Value::Array(frames)),
    ]))
}
