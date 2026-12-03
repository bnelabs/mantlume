//! Interpreted unit polygons on a common section datum and registered thermal properties.

use super::{Point, SECTION, point};
use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    packs::Pack,
    project::study::digest,
    research::{bounded, replay},
};
use std::collections::{BTreeMap, BTreeSet};

const STANDARD_GRAVITY_M_S2: f64 = 9.80665;

fn orientation(a: Point, b: Point, c: Point) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn edges(vertices: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    vertices
        .iter()
        .copied()
        .zip(vertices.iter().copied().cycle().skip(1))
}

fn on_segment(a: Point, b: Point, p: Point) -> bool {
    let epsilon = 1e-7;
    orientation(a, b, p).abs() <= epsilon * (b.0 - a.0).hypot(b.1 - a.1)
        && (a.0.min(b.0) - epsilon..=a.0.max(b.0) + epsilon).contains(&p.0)
        && (a.1.min(b.1) - epsilon..=a.1.max(b.1) + epsilon).contains(&p.1)
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    if [c, d].into_iter().any(|p| on_segment(a, b, p))
        || [a, b].into_iter().any(|p| on_segment(c, d, p))
    {
        return true;
    }
    let crosses = |a, b, c, d| {
        let (c, d) = (orientation(a, b, c), orientation(a, b, d));
        (c > 0.0 && d < 0.0) || (c < 0.0 && d > 0.0)
    };
    crosses(a, b, c, d) && crosses(c, d, a, b)
}

#[derive(PartialEq)]
enum Location {
    Outside,
    Boundary,
    Interior,
}

struct Unit<'a> {
    id: &'a str,
    vertices: Vec<Point>,
}

impl Unit<'_> {
    fn location(&self, p: Point) -> Location {
        let mut inside = false;
        for (a, b) in edges(&self.vertices) {
            if on_segment(a, b, p) {
                return Location::Boundary;
            }
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) {
                inside = !inside;
            }
        }
        if inside {
            Location::Interior
        } else {
            Location::Outside
        }
    }
}

fn read_units(value: &Value, length: f64) -> Result<Vec<Unit<'_>>, String> {
    let mut ids = BTreeSet::new();
    list(value, "interpreted unit polygons", 1, 64)?
        .iter()
        .map(|row| {
            fields(
                row,
                "interpreted unit polygon",
                &["id", "lithology", "source", "vertices"],
            )?;
            let id = label(row, "id")?;
            label(row, "lithology")?;
            label(row, "source")?;
            if !ids.insert(id) {
                return Err("Use a unique ID for each interpreted unit polygon.".into());
            }
            let mut vertices = list(field(row, "vertices")?, "unit polygon vertices", 3, 256)?
                .iter()
                .map(point)
                .collect::<Result<Vec<_>, _>>()?;
            if vertices.first() == vertices.last() {
                vertices.pop();
            }
            let invalid = vertices.len() < 3
                || vertices.iter().any(|p| {
                    !(0.0..=length + 1e-7).contains(&p.0) || !(-10_000.0..=250_000.0).contains(&p.1)
                })
                || edges(&vertices).any(|(a, b)| a == b);
            let area: f64 = edges(&vertices).map(|(a, b)| a.0 * b.1 - a.1 * b.0).sum();
            if invalid || area.abs() < 1e-8 {
                return Err(format!(
                    "Unit {id} needs positive area, distinct vertices and section bounds."
                ));
            }
            for (i, (a, b)) in edges(&vertices).enumerate() {
                if edges(&vertices).enumerate().skip(i + 2).any(|(j, (c, d))| {
                    !(i == 0 && j == vertices.len() - 1) && intersects(a, b, c, d)
                }) {
                    return Err(format!("Unit {id} has a self-intersecting boundary."));
                }
            }
            Ok(Unit { id, vertices })
        })
        .collect()
}

pub(super) fn interpretation(input: &Value, length: f64) -> Result<Value, String> {
    read_units(input, length)?;
    Ok(Value::object([
        ("geometry", "Interpreted polygons in profile distance and positive-down depth from the section's native vertical datum.".into()),
        ("units", input.clone()),
    ]))
}

pub(super) fn checked_section(input: &Value, packs: &[&Pack]) -> Result<Value, String> {
    if label(input, "format")? != SECTION {
        return Err("Supply a geological section build receipt.".into());
    }
    replay(input, packs)?
        .ok_or_else(|| "The geological section receipt could not be verified.".into())
}

pub(super) fn density_polygons(section: &Value, input: &Value) -> Result<Value, String> {
    let result = field(section, "result")?;
    let units = list(
        field(field(result, "interpreted_lithology")?, "units")?,
        "interpreted units",
        1,
        64,
    )?;
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for entry in list(input, "section density contrasts", 1, 64)? {
        fields(
            entry,
            "section density contrast",
            &["unit_id", "contrast_kg_m3", "source"],
        )?;
        let id = label(entry, "unit_id")?;
        label(entry, "source")?;
        if !seen.insert(id) {
            return Err(format!("Unit {id} has more than one density contrast."));
        }
        let unit = units
            .iter()
            .find(|unit| unit.get("id").and_then(Value::text) == Some(id))
            .ok_or_else(|| format!("No interpreted section unit {id}."))?;
        output.push(Value::object([
            ("id", id.into()),
            ("vertices", field(unit, "vertices")?.clone()),
            (
                "contrast_kg_m3",
                bounded(entry, "contrast_kg_m3", -10_000.0, 10_000.0)?.into(),
            ),
        ]));
    }
    Ok(Value::Array(output))
}

pub(super) struct Registration {
    pub(super) section_sha256: String,
    pub(super) top: f64,
    pub(super) units: Vec<Value>,
    pub(super) conductivity: Vec<f64>,
    pub(super) heat_production: Vec<f64>,
}

pub(super) fn thermal_registration(
    request: &Value,
    grid: &super::Grid,
    packs: &[&Pack],
) -> Result<Registration, String> {
    fields(
        request,
        "thermal section registration",
        &["section", "grid_top_depth_m", "assignments"],
    )?;
    let section = checked_section(field(request, "section")?, packs)?;
    let result = field(&section, "result")?;
    let length = bounded(result, "total_length_m", 0.0, 25_000_000.0)?;
    let top = bounded(request, "grid_top_depth_m", -10_000.0, 250_000.0)?;
    if (grid.nx - 1) as f64 * grid.dx > length + 1e-6
        || top + (grid.nz - 1) as f64 * grid.dz > 250_000.0
    {
        return Err("Register the conductive grid within the interpreted section bounds.".into());
    }
    let units = read_units(
        field(field(result, "interpreted_lithology")?, "units")?,
        length,
    )?;
    if units.iter().map(|unit| unit.vertices.len()).sum::<usize>() * grid.nx * grid.nz > 10_000_000
    {
        return Err("Reduce the number of unit vertices or thermal grid nodes.".into());
    }
    let mut materials = BTreeMap::new();
    for row in list(
        field(request, "assignments")?,
        "thermal property assignments",
        1,
        64,
    )? {
        fields(
            row,
            "thermal properties",
            &[
                "unit_id",
                "conductivity_w_m_k",
                "heat_production_w_m3",
                "source",
            ],
        )?;
        let id = label(row, "unit_id")?;
        label(row, "source")?;
        if !units.iter().any(|unit| unit.id == id)
            || materials
                .insert(
                    id,
                    (
                        bounded(row, "conductivity_w_m_k", 0.01, 100.0)?,
                        bounded(row, "heat_production_w_m3", 0.0, 0.001)?,
                    ),
                )
                .is_some()
        {
            return Err(format!(
                "Assign thermal properties once to a known unit. Check {id}."
            ));
        }
    }
    if materials.len() != units.len() {
        return Err(
            "Give explicitly sourced thermal properties for every interpreted unit.".into(),
        );
    }
    let mut assigned = Vec::with_capacity(grid.nx * grid.nz);
    let mut conductivity = grid.k.clone();
    let mut heat_production = grid.a.clone();
    for z in 0..grid.nz {
        for x in 0..grid.nx {
            let p = (x as f64 * grid.dx, top + z as f64 * grid.dz);
            let mut interior = None;
            let mut boundary = None;
            for unit in &units {
                match unit.location(p) {
                    Location::Interior => {
                        if interior.replace(unit.id).is_some() {
                            return Err(
                                "Two interpreted units overlap on a thermal grid node.".into()
                            );
                        }
                    }
                    Location::Boundary => {
                        boundary = Some(boundary.map_or(unit.id, |id: &str| id.min(unit.id)));
                    }
                    _ => {}
                }
            }
            let unit = interior.or(boundary);
            if let Some(id) = unit {
                let index = z * grid.nx + x;
                (conductivity[index], heat_production[index]) = materials[id];
            }
            assigned.push(unit.map_or(Value::Null, Value::from));
        }
    }
    Ok(Registration {
        section_sha256: digest(&section),
        top,
        units: assigned,
        conductivity,
        heat_production,
    })
}

pub(super) fn isograds(
    input: &Value,
    grid: &super::Grid,
    temperatures: &[f64],
    registration: Option<&Registration>,
) -> Result<Value, String> {
    let mut ids = BTreeSet::new();
    let top = registration.map_or(0.0, |input| input.top);
    let valid_material = |index: usize, unit: Option<&str>| {
        unit.is_none_or(|unit| {
            registration.is_some_and(|input| input.units[index].text() == Some(unit))
        })
    };
    let mut result = Vec::new();
    for row in list(input, "calibrated isograd criteria", 1, 32)? {
        fields(
            row,
            "calibrated isograd",
            &[
                "id",
                "reaction",
                "unit_id",
                "source",
                "temperature_c",
                "reference_pressure_gpa",
                "slope_c_per_gpa",
                "density_kg_m3",
                "minimum_pressure_gpa",
                "maximum_pressure_gpa",
                "minimum_temperature_c",
                "maximum_temperature_c",
            ],
        )?;
        let id = label(row, "id")?;
        label(row, "reaction")?;
        label(row, "source")?;
        if !ids.insert(id) {
            return Err("Use distinct isograd IDs.".into());
        }
        let material = row
            .get("unit_id")
            .map(|_| label(row, "unit_id"))
            .transpose()?;
        if let Some(id) = material
            && !registration
                .is_some_and(|input| input.units.iter().any(|unit| unit.text() == Some(id)))
        {
            return Err(format!(
                "The thermal grid has no interpreted unit {id} for this isograd."
            ));
        }
        let t0 = bounded(row, "temperature_c", -100.0, 2000.0)?;
        let t_min = bounded(row, "minimum_temperature_c", -100.0, t0)?;
        let t_max = bounded(row, "maximum_temperature_c", t0, 2000.0)?;
        let p0 = bounded(row, "reference_pressure_gpa", 0.0, 20.0)?;
        let p_min = bounded(row, "minimum_pressure_gpa", 0.0, p0)?;
        let p_max = bounded(row, "maximum_pressure_gpa", p0, 20.0)?;
        let slope = bounded(row, "slope_c_per_gpa", -2000.0, 2000.0)?;
        let density = bounded(row, "density_kg_m3", 1000.0, 7000.0)?;
        let pressure = |depth: f64| depth * density * STANDARD_GRAVITY_M_S2 / 1e9;
        let boundary = |p| t0 + slope * (p - p0);
        let mut crossings = Vec::new();
        for x in 0..grid.nx {
            let mut last: Option<f64> = None;
            for z in 0..grid.nz - 1 {
                let index = z * grid.nx + x;
                if !valid_material(index, material) || !valid_material(index + grid.nx, material) {
                    continue;
                }
                let depth = z as f64 * grid.dz;
                let a = temperatures[index] - boundary(pressure(depth));
                let b = temperatures[index + grid.nx] - boundary(pressure(depth + grid.dz));
                if a == b || !(a.min(b) <= 0.0 && a.max(b) >= 0.0) {
                    continue;
                }
                let depth = depth + grid.dz * a / (a - b);
                let p = pressure(depth);
                let temperature = boundary(p);
                if (p_min..=p_max).contains(&p)
                    && (t_min..=t_max).contains(&temperature)
                    && !last.is_some_and(|previous| (depth - previous).abs() < 1e-7)
                {
                    last = Some(depth);
                    crossings.push(Value::object([
                        ("distance_m", (x as f64 * grid.dx).into()),
                        ("depth_below_grid_top_m", depth.into()),
                        ("depth_below_section_datum_m", (top + depth).into()),
                        ("lithostatic_pressure_gpa", p.into()),
                        ("temperature_c", temperature.into()),
                    ]));
                }
            }
        }
        result.push(Value::object([
            ("criterion", row.clone()),
            ("standard_gravity_m_s2", STANDARD_GRAVITY_M_S2.into()),
            ("scope", "Projected crossing of a declared P–T reaction line under constant-density lithostatic pressure. Composition, reaction kinetics and fluid activities remain part of the interpretation.".into()),
            ("column_crossings", Value::Array(crossings)),
        ]));
    }
    Ok(Value::Array(result))
}
