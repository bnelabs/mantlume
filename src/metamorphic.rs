//! Formation-bound metamorphic equilibrium along a prescribed burial path.

use crate::aluminosilicate::{self, Equilibrium, PHASES, REFERENCE_PRESSURE_GPA};
use crate::data::Body;
use crate::experiment::{
    field, fields, label, list, locate, mapped_formation, number, observations,
};
use crate::json::{self, Value};
use crate::packs::Pack;

pub(crate) const FORMAT: &str = "mantlume-metamorphic-path/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-metamorphic-path-result/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/glen-roy-metamorphic-path.json");
const GLEN_ROY: &str = include_str!("../assets/glen-roy-metamorphic.json");
pub(crate) const MIN_P: f64 = 0.1;
pub(crate) const MAX_P: f64 = 1.2;
pub(crate) const MIN_T: f64 = 400.0;
pub(crate) const MAX_T: f64 = 800.0;
pub(crate) const GRAVITY_M_S2: f64 = 9.80665;

fn formation_and_material(request: &Value, installed: &[&Pack]) -> Result<(Value, Value), String> {
    let site = locate(field(request, "site")?)?;
    let reference = field(request, "formation")?;
    let material = field(request, "material")?;
    if reference.get("reference").is_none() {
        let formation = mapped_formation(reference, site, installed)?;
        fields(
            material,
            "material",
            &["sample_id", "mineral", "volume_percent", "source"],
        )?;
        label(material, "sample_id")?;
        label(material, "source")?;
        return Ok((formation, material.clone()));
    }

    let (formation, samples) = glen_roy_study(request)?;
    fields(material, "material", &["reference_sample"])?;
    let id = label(material, "reference_sample")?;
    let sample = list(&samples, "Glen Roy samples", 1, 8)?
        .iter()
        .find(|sample| {
            sample.get("id").and_then(Value::text) == Some(id)
                && sample.get("formation_code").and_then(Value::text)
                    == formation.get("code").and_then(Value::text)
        })
        .ok_or_else(|| format!("Glen Roy sample {id} is unavailable for this formation."))?;
    Ok((formation, sample.clone()))
}

pub(crate) fn glen_roy_study(request: &Value) -> Result<(Value, Value), String> {
    let site = locate(field(request, "site")?)?;
    let reference = field(request, "formation")?;
    fields(
        reference,
        "formation",
        &["reference", "version", "feature_id", "unit_code"],
    )?;
    let record = json::parse(GLEN_ROY)?;
    let mapped_site = locate(field(&record, "site")?)?;
    let formation = field(&record, "formation")?;
    if label(reference, "reference")? != label(&record, "id")?
        || label(reference, "version")? != label(&record, "version")?
        || number(reference, "feature_id")? != number(formation, "feature_id")?
        || label(reference, "unit_code")? != label(formation, "code")?
        || (site.lat - mapped_site.lat).abs() > 1e-7
        || (site.lon - mapped_site.lon).abs() > 1e-7
    {
        return Err(
            "The cached BGS formation record applies to the published Glen Roy sample site.".into(),
        );
    }
    Ok((
        Value::object([
            ("name", field(formation, "name")?.clone()),
            ("code", field(formation, "code")?.clone()),
            ("feature_id", field(formation, "feature_id")?.clone()),
            ("binding", "cached-survey-point-query".into()),
            ("record", formation.clone()),
            ("grid_reference", field(&record, "grid_reference")?.clone()),
            (
                "tectonic_context",
                field(&record, "tectonic_context")?.clone(),
            ),
        ]),
        field(&record, "samples")?.clone(),
    ))
}

struct Thermal {
    initial_c: f64,
    surface_c: f64,
    gradient_c_per_km: f64,
    relaxation_myr: f64,
}

impl Thermal {
    fn parse(input: &Value) -> Result<Self, String> {
        fields(
            input,
            "thermal model",
            &[
                "initial_temperature_c",
                "surface_temperature_c",
                "geotherm_c_per_km",
                "relaxation_myr",
            ],
        )?;
        Ok(Self {
            initial_c: bounded(input, "initial_temperature_c", MIN_T, MAX_T)?,
            surface_c: bounded(input, "surface_temperature_c", -50.0, 80.0)?,
            gradient_c_per_km: bounded(input, "geotherm_c_per_km", 5.0, 55.0)?,
            relaxation_myr: bounded(input, "relaxation_myr", 0.01, 100.0)?,
        })
    }
}

fn bounded(input: &Value, key: &str, minimum: f64, maximum: f64) -> Result<f64, String> {
    let value = number(input, key)?;
    if !(minimum..=maximum).contains(&value) {
        return Err(format!("{key} must be in {minimum}–{maximum}."));
    }
    Ok(value)
}

struct Knot<'a> {
    name: &'a str,
    elapsed_myr: f64,
    depth_km: f64,
    temperature_c: Option<f64>,
}

struct Path<'a> {
    density_kg_m3: f64,
    knots: Vec<Knot<'a>>,
    thermal: Option<Thermal>,
}

impl<'a> Path<'a> {
    fn parse(input: &'a Value) -> Result<Self, String> {
        fields(
            input,
            "tectonics",
            &["source", "density_kg_m3", "thermal", "knots"],
        )?;
        label(input, "source")?;
        let density_kg_m3 = bounded(input, "density_kg_m3", 2000.0, 3500.0)?;
        let thermal = input.get("thermal").map(Thermal::parse).transpose()?;
        let knots = list(field(input, "knots")?, "tectonic knots", 2, 12)?;
        let mut path = Self {
            density_kg_m3,
            thermal,
            knots: Vec::with_capacity(knots.len()),
        };
        for entry in knots {
            fields(
                entry,
                "path knot",
                &["name", "elapsed_myr", "depth_km", "temperature_c"],
            )?;
            let name = label(entry, "name")?;
            let elapsed_myr = bounded(entry, "elapsed_myr", 0.0, 1000.0)?;
            if path.knots.last().map_or(elapsed_myr != 0.0, |old| {
                elapsed_myr - old.elapsed_myr < 0.001
            }) {
                return Err(
                    "Start at 0 elapsed Myr and separate successive knots by at least 0.001 Myr."
                        .into(),
                );
            }
            let depth_km = bounded(entry, "depth_km", 0.0, 65.0)?;
            let pressure = path.pressure_at(depth_km);
            if !(MIN_P..=MAX_P).contains(&pressure) {
                return Err(format!(
                    "{name}: depth and density give {pressure:.4} GPa. Use {MIN_P}–{MAX_P} GPa."
                ));
            }
            let temperature_c = if path.thermal.is_some() {
                if entry.get("temperature_c").is_some() {
                    return Err("Choose a thermal model or temperatures at every path knot.".into());
                }
                None
            } else {
                Some(bounded(entry, "temperature_c", MIN_T, MAX_T)?)
            };
            path.knots.push(Knot {
                name,
                elapsed_myr,
                depth_km,
                temperature_c,
            });
        }
        Ok(path)
    }

    fn pressure_at(&self, depth_km: f64) -> f64 {
        REFERENCE_PRESSURE_GPA + self.density_kg_m3 * GRAVITY_M_S2 * depth_km * 1e-6
    }
}

struct Segment<'a> {
    knots: &'a [Knot<'a>],
    start_c: f64,
    thermal: Option<&'a Thermal>,
    math: crate::scalar_math::ScalarMath,
}

impl Segment<'_> {
    fn duration(&self) -> f64 {
        self.knots[1].elapsed_myr - self.knots[0].elapsed_myr
    }

    fn temperature_at(&self, fraction: f64) -> f64 {
        let Some(thermal) = self.thermal else {
            let end = self.knots[1]
                .temperature_c
                .expect("validated knot temperature");
            return self.start_c + fraction * (end - self.start_c);
        };
        let initial_target = thermal.surface_c + thermal.gradient_c_per_km * self.knots[0].depth_km;
        let target_change = thermal.gradient_c_per_km
            * (self.knots[1].depth_km - self.knots[0].depth_km)
            * fraction;
        let duration = fraction * self.duration() / thermal.relaxation_myr;
        let relaxation = -self.math.exp_m1(-duration);
        let ramp = if duration < 1e-4 {
            duration * (0.5 - duration / 6.0 + duration * duration / 24.0)
        } else {
            1.0 - relaxation / duration
        };
        self.start_c + relaxation * (initial_target - self.start_c) + ramp * target_change
    }

    fn check_temperature(&self) -> Result<(), String> {
        let mut extreme = self.temperature_at(1.0);
        let end = extreme;
        if let Some(thermal) = self.thermal {
            let start = &self.knots[0];
            let initial_target = thermal.surface_c + thermal.gradient_c_per_km * start.depth_km;
            let initial_rate = (initial_target - self.start_c) / thermal.relaxation_myr;
            let slope = thermal.gradient_c_per_km * (self.knots[1].depth_km - start.depth_km)
                / self.duration();
            let decay_at_extreme = -slope / (initial_rate - slope);
            if (0.0..1.0).contains(&decay_at_extreme) && decay_at_extreme > 0.0 {
                let fraction =
                    -thermal.relaxation_myr * self.math.ln(decay_at_extreme) / self.duration();
                if fraction < 1.0 {
                    extreme = self.temperature_at(fraction);
                }
            }
        }
        if [end, extreme]
            .into_iter()
            .all(|t| (MIN_T..=MAX_T).contains(&t))
        {
            Ok(())
        } else {
            Err(format!(
                "The path to {} leaves the {MIN_T}–{MAX_T} °C aluminosilicate model domain.",
                self.knots[1].name
            ))
        }
    }
}

pub(crate) struct PathFrame<'a> {
    waypoint: Option<&'a str>,
    pub(crate) elapsed_myr: f64,
    depth_km: f64,
    pub(crate) pressure_gpa: f64,
    pub(crate) temperature_c: f64,
}

impl PathFrame<'_> {
    pub(crate) fn fields(&self) -> [(&'static str, Value); 5] {
        [
            ("waypoint", self.waypoint.map_or(Value::Null, Value::from)),
            ("elapsed_myr", self.elapsed_myr.into()),
            ("depth_km", self.depth_km.into()),
            ("pressure_gpa", self.pressure_gpa.into()),
            ("temperature_c", self.temperature_c.into()),
        ]
    }
}

pub(crate) fn trajectory(request: &Value) -> Result<(Vec<PathFrame<'_>>, &'static str), String> {
    trajectory_with_math(request, crate::scalar_math::ScalarMath::Legacy)
}

pub(crate) fn trajectory_with_math(
    request: &Value,
    math: crate::scalar_math::ScalarMath,
) -> Result<(Vec<PathFrame<'_>>, &'static str), String> {
    let path = Path::parse(field(request, "tectonics")?)?;
    let steps = request.get("steps_per_segment").map_or(Ok(24.0), |_| {
        bounded(request, "steps_per_segment", 4.0, 64.0)
    })?;
    if steps.fract() != 0.0 {
        return Err("Use a whole number for steps_per_segment.".into());
    }
    let steps = steps as usize;
    let mut start_c = path.thermal.as_ref().map_or_else(
        || path.knots[0].temperature_c.expect("validated first knot"),
        |thermal| thermal.initial_c,
    );
    let mut frames = Vec::with_capacity((path.knots.len() - 1) * steps + 1);
    for (index, knots) in path.knots.windows(2).enumerate() {
        let segment = Segment {
            knots,
            start_c,
            thermal: path.thermal.as_ref(),
            math,
        };
        segment.check_temperature()?;
        let first_step = usize::from(index > 0);
        for step in first_step..=steps {
            let fraction = step as f64 / steps as f64;
            let elapsed_myr = if step == steps {
                knots[1].elapsed_myr
            } else {
                knots[0].elapsed_myr + fraction * segment.duration()
            };
            let (depth_km, waypoint) = match step {
                0 => (knots[0].depth_km, Some(knots[0].name)),
                end if end == steps => (knots[1].depth_km, Some(knots[1].name)),
                _ => (
                    knots[0].depth_km + fraction * (knots[1].depth_km - knots[0].depth_km),
                    None,
                ),
            };
            frames.push(PathFrame {
                waypoint,
                elapsed_myr,
                depth_km,
                pressure_gpa: path.pressure_at(depth_km),
                temperature_c: segment.temperature_at(fraction),
            });
        }
        start_c = segment.temperature_at(1.0);
    }
    let temperature_model = if path.thermal.is_some() {
        "first-order-thermal-relaxation"
    } else {
        "prescribed-knot-temperatures"
    };
    Ok((frames, temperature_model))
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "metamorphic path",
        &[
            "format",
            "site",
            "formation",
            "material",
            "tectonics",
            "evidence",
            "steps_per_segment",
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let (formation, material) = formation_and_material(request, installed)?;
    let mineral = label(&material, "mineral")?;
    let volume_cm3_mol = aluminosilicate::reference_volume_cm3_mol(mineral)
        .ok_or("Choose andalusite, kyanite or sillimanite as the measured phase.")?;
    let percent = bounded(&material, "volume_percent", 0.0, 100.0)?;
    if percent <= 0.0 {
        return Err("This experiment needs a positive measured Al₂SiO₅ volume percentage.".into());
    }
    let inventory = 10.0 * percent / volume_cm3_mol;
    let (path, temperature_model) = trajectory(request)?;
    let evidence = observations(request, installed, Body::Earth)?;
    let mut frames = Vec::with_capacity(path.len());
    let mut switches = Vec::new();
    let mut previous = None::<(usize, f64)>;
    for frame in path {
        let equilibrium = Equilibrium::at(frame.pressure_gpa, frame.temperature_c);
        if let Some(current) = equilibrium.unique() {
            if let Some((prior, time)) = previous
                && prior != current
            {
                switches.push(Value::object([
                    ("from", PHASES[prior].into()),
                    ("to", PHASES[current].into()),
                    ("elapsed_myr_lower", time.into()),
                    ("elapsed_myr_upper", frame.elapsed_myr.into()),
                ]));
            }
            previous = Some((current, frame.elapsed_myr));
        }
        frames.push(Value::object(frame.fields().into_iter().chain([
            ("stable_phases", equilibrium.stable_phases()),
            ("phases", equilibrium.phases(inventory)),
        ])));
    }
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("model", "metamorphic-al2sio5-hp2011/v1".into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("thermodynamics", Value::object([
            ("source", aluminosilicate::SOURCE.into()),
            ("dataset", "Holland and Powell 2011, Tables 2a and 2c, original publication".into()),
            ("laboratory_comparison", aluminosilicate::CHECK.into()),
        ])),
        ("pressure_model", "lithostatic-constant-density".into()),
        ("temperature_model", temperature_model.into()),
        ("gravity_m_s2", GRAVITY_M_S2.into()),
        ("pressure_reference_gpa", REFERENCE_PRESSURE_GPA.into()),
        ("domain", Value::object([
            ("pressure_gpa", Value::Array(vec![MIN_P.into(), MAX_P.into()])),
            ("temperature_c", Value::Array(vec![MIN_T.into(), MAX_T.into()])),
        ])),
        ("formation", formation),
        ("material", material),
        ("closed_reactive_pool", Value::object([
            ("basis", "one litre of reference rock with a fixed measured Al2SiO5 pool".into()),
            ("formula", "Al2SiO5".into()),
            ("moles_per_reference_litre", inventory.into()),
            ("grams_per_reference_litre", (inventory * aluminosilicate::MASS_G_MOL).into()),
            ("reference_molar_volume_cm3", volume_cm3_mol.into()),
            ("constraint", "The phase amounts sum to this inventory, including when individual amounts are undetermined at a tie.".into()),
        ])),
        ("request", request.clone()),
        ("observations", evidence),
        ("frames", Value::Array(frames)),
        ("resolved_phase_switches", Value::Array(switches)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(value: &mut Value, key: &str, new: Value) {
        let Value::Object(fields) = value else {
            panic!("expected an object");
        };
        fields.insert(key.to_owned(), new);
    }

    #[test]
    fn laboratory_mode_sets_inventory_and_tectonics_switches_phase() {
        let mut request = json::parse(EXAMPLE).unwrap();
        let first_result = run(&request, &[]).unwrap();
        let frames = list(first_result.get("frames").unwrap(), "frames", 73, 73).unwrap();
        let expected = ["andalusite", "kyanite", "sillimanite", "andalusite"];
        for (index, phase) in [0, 24, 48, 72].into_iter().zip(expected) {
            assert_eq!(
                frames[index].get("stable_phases"),
                Some(&Value::Array(vec![phase.into()]))
            );
        }
        // Burial and subsequent heating share a depth. The changing
        // temperature alone accounts for the second phase switch.
        assert_eq!(
            frames[24].get("pressure_gpa"),
            frames[48].get("pressure_gpa")
        );
        assert!((number(&frames[24], "temperature_c").unwrap() - 495.544569).abs() < 0.002);
        change(
            &mut request,
            "material",
            Value::object([("reference_sample", "UGR1".into())]),
        );
        let other = run(&request, &[]).unwrap();
        let amount = |result: &Value| {
            number(
                result.get("closed_reactive_pool").unwrap(),
                "moles_per_reference_litre",
            )
            .unwrap()
        };
        assert!((amount(&first_result) / amount(&other) - 16.0).abs() < 1e-10);
        assert_eq!(
            first_result.get("resolved_phase_switches"),
            other.get("resolved_phase_switches")
        );

        change(
            &mut request,
            "site",
            Value::object([
                ("latitude", 56.8.into()),
                ("longitude", (-4.68949223).into()),
            ]),
        );
        assert!(
            run(&request, &[])
                .unwrap_err()
                .contains("published Glen Roy sample site")
        );
    }
}
