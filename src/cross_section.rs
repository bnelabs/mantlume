//! Source-pinned section observations and explicit 2D gravity and conduction.

mod heat_flow;
mod lithology;
mod mapped_faults;
mod restore;

pub(crate) use restore::{RESTORE, restore};

use crate::{
    data::Body,
    experiment::{Reference, field, fields, label, list, locate, number},
    json::Value,
    packs::{Kind, Pack, profile::Profile, subsurface::Section},
    research::{bounded, count, receipt},
};

pub(crate) const SECTION: &str = "crustal-cross-section-2d/v1";
pub(crate) const ASSEMBLY: &str = "palikoi-geological-section-assembly/1";
pub(crate) const GRAVITY: &str = "talwani-polygon-gravity/v1";
pub(crate) const THERMAL: &str = "steady-conductive-section-2d/v1";
const G: f64 = 6.674_30e-11;

type Point = (f64, f64);

pub(crate) fn assemble(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "geological section assembly",
        &["section", "gravity", "thermal", "restoration"],
    )?;
    let section = lithology::checked_section(field(request, "section")?, packs)?;
    let digest = crate::project::study::digest(&section);
    let mut evidence = Vec::new();
    for (key, format) in [
        ("gravity", GRAVITY),
        ("thermal", THERMAL),
        ("restoration", RESTORE),
    ] {
        if let Some(saved) = request.get(key) {
            if label(saved, "format")? != format {
                return Err(format!("Use a {format} receipt for {key}."));
            }
            let replay = crate::research::replay(saved, packs)?
                .ok_or("The physical section receipt could not be replayed.")?;
            let result = field(&replay, "result")?;
            if label(result, "section_sha256")? != digest {
                return Err(format!(
                    "{key} was registered to a different geological section."
                ));
            }
            evidence.push((key, result.clone()));
        }
    }
    if evidence.is_empty() {
        return Err("Include registered gravity, thermal or both in the section assembly.".into());
    }
    evidence.extend([
        ("section", field(&section, "result")?.clone()),
        ("section_sha256", digest.into()),
    ]);
    Ok(receipt(ASSEMBLY, request, Value::object(evidence)))
}

fn dimensions(data: &Value, length: usize, bounds: (f64, f64)) -> Result<Vec<f64>, String> {
    let valid = |value: &Value| {
        value
            .number()
            .filter(|v| (bounds.0..=bounds.1).contains(v))
            .ok_or_else(|| format!("Provide values between {} and {}.", bounds.0, bounds.1))
    };
    if data.number().is_some() {
        Ok(vec![valid(data)?; length])
    } else {
        list(data, "section array", length, length)?
            .iter()
            .map(valid)
            .collect()
    }
}

pub(crate) fn build(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "section transect",
        &[
            "body",
            "start",
            "end",
            "samples",
            "terrain",
            "survey_layers",
            "fault_layers",
            "borehole_layers",
            "borehole_swath_m",
            "structure_projections",
            "interpreted_units",
        ],
    )?;
    let body = Body::ALL
        .into_iter()
        .find(|body| request.get("body").and_then(Value::text) == Some(body.name()))
        .ok_or("Choose a supported atlas body.")?;
    let start = locate(field(request, "start")?)?;
    let end = locate(field(request, "end")?)?;
    let terrain = Reference::resolve(field(request, "terrain")?, packs, body)?;
    let profile = Profile::sample(
        terrain.pack,
        terrain.layer,
        start,
        end,
        count(request, "samples", 2, 5000)?,
    )?;
    let contexts = |key| {
        request.get(key).map_or(Ok(Vec::new()), |value| {
            list(value, "section context layers", 0, 16)?
                .iter()
                .map(|entry| Reference::resolve(entry, packs, body))
                .collect()
        })
    };
    let surveys = contexts("survey_layers")?;
    if surveys.iter().any(|entry| entry.layer.kind != Kind::Areas) {
        return Err("Choose polygon layers for mapped surface units.".into());
    }
    let length = profile
        .samples
        .last()
        .ok_or("Missing terrain samples.")?
        .distance_m;
    let mut tracks = Vec::new();
    for survey in surveys {
        let mut records = Vec::new();
        let mut brackets = Vec::new();
        let mut previous: Option<(f64, Vec<u64>)> = None;
        for sample in &profile.samples {
            let at = survey
                .layer
                .at(sample.coordinate.lat, sample.coordinate.lon)?;
            let matches = field(&at, "data")?;
            let ids = list(matches, "containing features", 0, 64)?
                .iter()
                .filter_map(|record| record.get("feature_id").and_then(Value::u64))
                .collect::<Vec<_>>();
            if let Some((distance, prior_ids)) = previous
                && prior_ids != ids
            {
                brackets.push(Value::object([
                    ("lower_distance_m", distance.into()),
                    ("upper_distance_m", sample.distance_m.into()),
                ]));
            }
            previous = Some((sample.distance_m, ids));
            records.push(Value::object([
                ("distance_m", sample.distance_m.into()),
                ("containing_units", matches.clone()),
            ]));
        }
        tracks.push(Value::object([
            ("source", survey.provenance()?),
            ("manifest_sha256", survey.pack.manifest_sha256().into()),
            ("layer_sha256", survey.layer.digest()?.into()),
            ("contacts_bracketed_by_sampling", Value::Array(brackets)),
            ("trace", Value::Array(records)),
        ]));
    }
    let swath = if request.get("borehole_swath_m").is_some() {
        bounded(request, "borehole_swath_m", 0.0, 200_000.0)?
    } else {
        2000.0
    };
    let boreholes = contexts("borehole_layers")?
        .into_iter()
        .map(|borehole| {
            Section::sample(borehole.pack, borehole.layer, start, end, swath)
                .map(|section| section.report())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let structures = request
        .get("structure_projections")
        .map_or(Ok(Vec::new()), |value| {
            list(value, "explicit structure projections", 0, 512)?
                .iter()
                .map(|projection| {
                    fields(
                        projection,
                        "section structure",
                        &[
                            "source",
                            "distance_m",
                            "apparent_dip_deg",
                            "throw_m",
                            "maximum_depth_m",
                        ],
                    )?;
                    label(projection, "source")?;
                    let distance = bounded(projection, "distance_m", 0.0, length)?;
                    let dip = bounded(projection, "apparent_dip_deg", -90.0, 90.0)?;
                    if dip.abs() < 0.01 {
                        return Err("Use an apparent dip magnitude of at least 0.01°.".into());
                    }
                    let depth = bounded(projection, "maximum_depth_m", 0.0, 200_000.0)?;
                    let _ = number(projection, "throw_m")?;
                    let offset = depth * dip.to_radians().cos() / dip.to_radians().sin();
                    Ok(Value::object([
                        ("source_assumption", projection.clone()),
                        ("surface_distance_m", distance.into()),
                        ("bottom_distance_m", (distance + offset).into()),
                        ("depth_below_surface_m", depth.into()),
                    ]))
                })
                .collect::<Result<Vec<_>, String>>()
        })?;
    let surface = profile
        .samples
        .iter()
        .map(|sample| {
            Value::object([
                ("distance_m", sample.distance_m.into()),
                ("latitude", sample.coordinate.lat.into()),
                ("longitude", sample.coordinate.lon.into()),
                (
                    "elevation_m",
                    sample.elevation_m().map_or(Value::Null, Value::from),
                ),
                (
                    "grid_row",
                    sample
                        .cell
                        .as_ref()
                        .map_or(Value::Null, |cell| (cell.row as f64).into()),
                ),
                (
                    "grid_column",
                    sample
                        .cell
                        .as_ref()
                        .map_or(Value::Null, |cell| (cell.column as f64).into()),
                ),
            ])
        })
        .collect();
    let mut result = Value::object([
        ("terrain_source", terrain.provenance()?),
        (
            "terrain_manifest_sha256",
            terrain.pack.manifest_sha256().into(),
        ),
        ("terrain_layer_sha256", terrain.layer.digest()?.into()),
        ("vertical_datum", profile.datum.into()),
        ("total_length_m", length.into()),
        ("surface", Value::Array(surface)),
        ("survey_sections", Value::Array(tracks)),
        ("borehole_sections", Value::Array(boreholes)),
        ("structure_projections", Value::Array(structures)),
    ]);
    if request.get("fault_layers").is_some()
        && let Value::Object(fields) = &mut result
    {
        fields.insert(
            "mapped_fault_crossings".into(),
            mapped_faults::crossings(start, end, body, &contexts("fault_layers")?)?,
        );
    }
    if let (Some(units), Value::Object(fields)) = (request.get("interpreted_units"), &mut result) {
        fields.insert(
            "interpreted_lithology".into(),
            lithology::interpretation(units, length)?,
        );
    }
    Ok(receipt(SECTION, request, result))
}

pub(crate) fn polygon_gravity(vertices: &[(f64, f64)], station: (f64, f64), contrast: f64) -> f64 {
    polygon(vertices, station, contrast)
}

fn polygon(vertices: &[Point], station: Point, contrast: f64) -> f64 {
    let origin = vertices[0];
    let edges = vertices.iter().zip(vertices.iter().cycle().skip(1));
    let area_twice = edges
        .clone()
        .map(|(&(x0, z0), &(x1, z1))| {
            (x0 - origin.0) * (z1 - origin.1) - (x1 - origin.0) * (z0 - origin.1)
        })
        .sum::<f64>();
    let scale = vertices
        .iter()
        .map(|&(x, z)| (x - station.0).hypot(z - station.1))
        .fold(1.0, f64::max);
    let mut total = 0.0;
    let mut correction = 0.0;
    for (&(x0, z0), &(x1, z1)) in edges {
        let (dx, dz) = (x1 - x0, z1 - z0);
        let length = dx.hypot(dz);
        if dx == 0.0 || length == 0.0 {
            continue;
        }
        let (ux, uz) = (dx / length, dz / length);
        let (x, z) = (x0 - station.0, z0 - station.1);
        let along = x * ux + z * uz;
        let normal = (x * uz - z * ux).abs();
        let primitive = |s: f64| {
            if s == 0.0 {
                0.0
            } else {
                s * ((s.hypot(normal) / scale).ln() - 1.0) + normal * s.atan2(normal)
            }
        };
        let term = (primitive(along + length) - primitive(along)) * ux - correction;
        let next = total + term;
        correction = (next - total) - term;
        total = next;
    }
    -2.0 * G * 1e5 * contrast * area_twice.signum() * total
}

fn point(value: &Value) -> Result<Point, String> {
    let coordinates = dimensions(value, 2, (-1e9, 1e9))?;
    if value.number().is_some() {
        return Err("Supply a [distance_m, depth_m] coordinate pair.".into());
    }
    Ok((coordinates[0], coordinates[1]))
}

pub(crate) fn gravity(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "2D gravity request",
        &[
            "source",
            "density_polygons",
            "stations",
            "section",
            "section_density_contrasts",
        ],
    )?;
    label(request, "source")?;
    let section = request
        .get("section")
        .map(|section| lithology::checked_section(section, packs))
        .transpose()?;
    let registered = match (section.as_ref(), request.get("section_density_contrasts")) {
        (Some(section), Some(contrasts)) if request.get("density_polygons").is_none() => {
            Some(lithology::density_polygons(section, contrasts)?)
        }
        (Some(_), _) | (_, Some(_)) => {
            return Err("Provide a registered section and its density contrasts together, or supply standalone density polygons.".into())
        }
        (None, None) => None,
    };
    let selected = registered
        .as_ref()
        .map_or_else(|| field(request, "density_polygons"), Ok)?;
    let polygons = list(selected, "density polygons", 1, 64)?
        .iter()
        .map(|polygon| {
            fields(
                polygon,
                "density polygon",
                &["id", "vertices", "contrast_kg_m3"],
            )?;
            let mut vertices = list(field(polygon, "vertices")?, "vertices", 3, 20_000)?
                .iter()
                .map(point)
                .collect::<Result<Vec<_>, _>>()?;
            if vertices.first() == vertices.last() {
                vertices.pop();
            }
            let unique = vertices.len() >= 3
                && vertices
                    .iter()
                    .zip(vertices.iter().cycle().skip(1))
                    .all(|(a, b)| a != b);
            let area = vertices
                .iter()
                .zip(vertices.iter().cycle().skip(1))
                .map(|(a, b)| a.0 * b.1 - a.1 * b.0)
                .sum::<f64>();
            if !unique || area.abs() <= 1e-10 {
                return Err(
                    "Give a nondegenerate density polygon with distinct neighboring vertices."
                        .into(),
                );
            }
            Ok((
                label(polygon, "id")?,
                vertices,
                bounded(polygon, "contrast_kg_m3", -10_000.0, 10_000.0)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let stations = list(field(request, "stations")?, "gravity stations", 1, 5000)?;
    let maximum_station = section.as_ref().map_or(Ok(1e9), |section| {
        number(field(section, "result")?, "total_length_m")
    })?;
    if polygons
        .iter()
        .map(|(_, vertices, _)| vertices.len())
        .sum::<usize>()
        * stations.len()
        > 6_000_000
    {
        return Err("Reduce the number of stations or polygon vertices.".into());
    }
    let results = stations
        .iter()
        .map(|station| {
            fields(
                station,
                "gravity station",
                &["id", "distance_m", "depth_m", "observed_mgal"],
            )?;
            let location = (
                bounded(
                    station,
                    "distance_m",
                    if section.is_some() { 0.0 } else { -1e9 },
                    maximum_station,
                )?,
                bounded(station, "depth_m", -1e9, 1e9)?,
            );
            let mut anomaly = 0.0;
            let mut terms = Vec::new();
            for (id, vertices, contrast) in &polygons {
                let value = polygon(vertices, location, *contrast);
                anomaly += value;
                terms.push(Value::object([
                    ("id", (*id).into()),
                    ("vertical_gravity_mgal", value.into()),
                ]));
            }
            let residual = station
                .get("observed_mgal")
                .map(|_| number(station, "observed_mgal").map(|value| value - anomaly))
                .transpose()?;
            Ok(Value::object([
                ("id", label(station, "id")?.into()),
                ("distance_m", location.0.into()),
                ("depth_m", location.1.into()),
                ("vertical_gravity_mgal", anomaly.into()),
                (
                    "observed_minus_modeled_mgal",
                    residual.map_or(Value::Null, Value::from),
                ),
                ("polygon_contributions", Value::Array(terms)),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut result = Value::object([
        ("gravity_constant_m3_kg_s2", G.into()),
        ("stations", Value::Array(results)),
        ("sign", "positive downwards".into()),
        ("strike", "infinite".into()),
        ("citation", "https://doi.org/10.1029/JZ064i001p00049".into()),
    ]);
    if let (Some(section), Value::Object(fields)) = (section, &mut result) {
        fields.insert(
            "section_sha256".into(),
            crate::project::study::digest(&section).into(),
        );
    }
    Ok(receipt(GRAVITY, request, result))
}

#[derive(Clone)]
pub(crate) struct Grid {
    pub(crate) nx: usize,
    pub(crate) nz: usize,
    pub(crate) dx: f64,
    pub(crate) dz: f64,
    pub(crate) k: Vec<f64>,
    pub(crate) a: Vec<f64>,
    pub(crate) surface: Vec<f64>,
    pub(crate) base: Vec<f64>,
    pub(crate) sides: Option<[Vec<f64>; 2]>,
}

impl Grid {
    pub(crate) fn surface_flux(&self, temperature: &[f64]) -> Vec<f64> {
        let (_, vertical) = self.coefficients();
        (0..self.nx)
            .map(|x| (temperature[x + self.nx] - temperature[x]) * vertical[x] * self.dz)
            .collect()
    }

    fn coefficients(&self) -> (Vec<f64>, Vec<f64>) {
        let harmonic = |a, b| 2.0 * a * b / (a + b);
        let mut wx = vec![0.0; self.k.len()];
        let mut wz = wx.clone();
        for z in 0..self.nz {
            for x in 0..self.nx {
                let i = z * self.nx + x;
                if x + 1 < self.nx {
                    wx[i] = harmonic(self.k[i], self.k[i + 1]) / self.dx.powi(2);
                }
                if z + 1 < self.nz {
                    wz[i] = harmonic(self.k[i], self.k[i + self.nx]) / self.dz.powi(2);
                }
            }
        }
        (wx, wz)
    }

    pub(crate) fn solve(&self) -> Result<(Vec<f64>, f64, usize), String> {
        let nx = self.nx;
        let nz = self.nz;
        let (wx, wz) = self.coefficients();
        let mut t = Vec::with_capacity(nx * nz);
        for z in 0..nz {
            let fraction = z as f64 / (nz - 1) as f64;
            t.extend(
                self.surface
                    .iter()
                    .zip(&self.base)
                    .map(|(a, b)| a + (b - a) * fraction),
            );
        }
        let (x_start, x_end) = if let Some([left, right]) = &self.sides {
            for z in 1..nz - 1 {
                t[z * nx] = left[z];
                t[z * nx + nx - 1] = right[z];
            }
            (1, nx - 1)
        } else {
            (0, nx)
        };

        let mut residual = f64::INFINITY;
        let max_steps = (85_000_000 / (nx * nz)).min(30_000);
        for step in 1..=max_steps {
            let mut max_delta: f64 = 0.0;
            for z in 1..nz - 1 {
                for x in x_start..x_end {
                    let i = z * nx + x;
                    let mut weight = wz[i - nx] + wz[i];
                    let mut numerator = self.a[i] + wz[i - nx] * t[i - nx] + wz[i] * t[i + nx];
                    if x > 0 {
                        weight += wx[i - 1];
                        numerator += wx[i - 1] * t[i - 1];
                    }
                    if x + 1 < nx {
                        weight += wx[i];
                        numerator += wx[i] * t[i + 1];
                    }
                    let update = numerator / weight - t[i];
                    t[i] += 1.65 * update;
                    max_delta = max_delta.max(update.abs());
                }
            }
            residual = max_delta;
            if !residual.is_finite() {
                break;
            }
            if residual < 1e-8 {
                return Ok((t, residual, step));
            }
        }
        Err(format!(
            "Conductive section did not reach a 1e-8 °C update tolerance. Last maximum update {residual:.6e} °C."
        ))
    }
}

pub(crate) fn thermal(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "conductive section",
        &[
            "source",
            "width",
            "height",
            "dx_m",
            "dz_m",
            "conductivity_w_m_k",
            "heat_production_w_m3",
            "surface_c",
            "base_c",
            "left_c",
            "right_c",
            "isotherms_c",
            "heat_flow_calibration",
            "section_materials",
            "isograds",
        ],
    )?;
    label(request, "source")?;
    let nx = count(request, "width", 3, 384)?;
    let nz = count(request, "height", 3, 384)?;
    if nx * nz > 50_000 {
        return Err("Use no more than 50,000 thermal nodes.".into());
    }
    let boundary = |key, length| dimensions(field(request, key)?, length, (-273.15, 5000.0));
    let sides = match (request.get("left_c"), request.get("right_c")) {
        (None, None) => None,
        (Some(_), Some(_)) => Some([boundary("left_c", nz)?, boundary("right_c", nz)?]),
        _ => return Err("Supply both left and right boundary temperatures or omit both.".into()),
    };
    let mut grid = Grid {
        nx,
        nz,
        dx: bounded(request, "dx_m", 0.1, 100_000.0)?,
        dz: bounded(request, "dz_m", 0.1, 100_000.0)?,
        k: dimensions(
            field(request, "conductivity_w_m_k")?,
            nx * nz,
            (0.01, 100.0),
        )?,
        a: dimensions(
            field(request, "heat_production_w_m3")?,
            nx * nz,
            (0.0, 0.001),
        )?,
        surface: boundary("surface_c", nx)?,
        base: boundary("base_c", nx)?,
        sides,
    };
    let registration = request
        .get("section_materials")
        .map(|registration| lithology::thermal_registration(registration, &grid, packs))
        .transpose()?;
    if let Some(registration) = &registration {
        grid.k.clone_from(&registration.conductivity);
        grid.a.clone_from(&registration.heat_production);
    }
    let (mut t, mut residual, mut iterations) = grid.solve()?;
    let calibration = if let Some(input) = request.get("heat_flow_calibration") {
        let fit = heat_flow::fit(input, &grid, &t, packs)?;
        for temperature in &mut grid.base {
            *temperature += fit.offset_c;
        }
        (t, residual, iterations) = grid.solve()?;
        Some(fit.receipt(&grid.surface_flux(&t)))
    } else {
        None
    };
    let flow = grid.surface_flux(&t).into_iter().map(Value::from).collect();
    let isotherms = request
        .get("isotherms_c")
        .map_or(Ok(Vec::new()), |values| {
            list(values, "isotherms", 0, 32)?
                .iter()
                .map(|value| {
                    let temperature = value
                        .number()
                        .filter(|value| value.is_finite())
                        .ok_or("Use finite isotherm temperatures.")?;
                    let mut points = Vec::new();
                    for x in 0..nx {
                        for z in 0..nz - 1 {
                            let (a, b) = (t[z * nx + x], t[(z + 1) * nx + x]);
                            if a != b && (temperature >= a.min(b) && temperature < a.max(b)) {
                                points.push(Value::object([
                                    ("distance_m", (x as f64 * grid.dx).into()),
                                    (
                                        "depth_m",
                                        ((z as f64 + (temperature - a) / (b - a)) * grid.dz).into(),
                                    ),
                                ]));
                            }
                        }
                    }
                    Ok(Value::object([
                        ("temperature_c", temperature.into()),
                        ("column_crossings", Value::Array(points)),
                    ]))
                })
                .collect::<Result<Vec<_>, String>>()
        })?;
    let isograds = request
        .get("isograds")
        .map(|input| lithology::isograds(input, &grid, &t, registration.as_ref()))
        .transpose()?;
    let mut result = Value::object([
        ("width", (nx as f64).into()),
        ("height", (nz as f64).into()),
        ("dx_m", grid.dx.into()),
        ("dz_m", grid.dz.into()),
        ("iterations", (iterations as f64).into()),
        ("maximum_last_update_c", residual.into()),
        (
            "method",
            "harmonic-face finite difference with successive over-relaxation".into(),
        ),
        (
            "sides",
            if grid.sides.is_some() {
                "fixed temperature".into()
            } else {
                "insulating".into()
            },
        ),
        (
            "temperature_c",
            Value::Array(t.into_iter().map(Value::from).collect()),
        ),
        ("first_face_upward_heat_flow_w_m2", Value::Array(flow)),
        ("isotherms", Value::Array(isotherms)),
    ]);
    if let Value::Object(fields) = &mut result {
        if let Some(calibration) = calibration {
            fields.insert("surface_heat_flow_calibration".into(), calibration);
        }
        if let Some(registration) = registration {
            fields.insert("section_sha256".into(), registration.section_sha256.into());
            fields.insert(
                "grid_top_depth_below_section_datum_m".into(),
                registration.top.into(),
            );
            fields.insert("thermal_unit_ids".into(), Value::Array(registration.units));
        }
        if let Some(isograds) = isograds {
            fields.insert("projected_isograds".into(), isograds);
        }
    }
    Ok(receipt(THERMAL, request, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    #[test]
    fn cylinder_and_bouguer_slab_agree_with_analytic_limits() {
        let contrast = 600.0;
        let cylinder: Vec<_> = (0..8192)
            .map(|index| {
                let angle = TAU * f64::from(index) / 8192.0;
                (200.0 * angle.cos(), 1000.0 + 200.0 * angle.sin())
            })
            .collect();
        let expected = 2.0 * G * PI * contrast * 200.0_f64.powi(2) / 1000.0 * 1e5;
        assert!((polygon(&cylinder, (0.0, 0.0), contrast) - expected).abs() < 1e-6);
        let mut slab = [(-1e9, 100.0), (1e9, 100.0), (1e9, 300.0), (-1e9, 300.0)];
        let expected = 2.0 * G * PI * contrast * 200.0 * 1e5;
        assert!((polygon(&slab, (0.0, 0.0), contrast) - expected).abs() < 1e-6);
        slab.reverse();
        assert!((polygon(&slab, (0.0, 0.0), contrast) - expected).abs() < 1e-6);
    }

    #[test]
    fn layered_conductivity_matches_constant_flux_solution() {
        let nx = 5;
        let nz = 15;
        let k: Vec<_> = (0..nz)
            .flat_map(|z| [if z < 7 { 2.0 } else { 3.0 }; 5])
            .collect();
        let mut resistance = vec![0.0];
        for z in 1..nz {
            resistance.push(resistance[z - 1] + 50.0 / k[(z - 1) * nx] + 50.0 / k[z * nx]);
        }
        let grid = Grid {
            nx,
            nz,
            dx: 100.0,
            dz: 100.0,
            k,
            a: vec![0.0; nx * nz],
            surface: vec![0.0; nx],
            base: vec![100.0; nx],
            sides: None,
        };
        let (temperatures, _, _) = grid.solve().unwrap();
        let flow = 100.0 / resistance[nz - 1];
        for (z, rows) in temperatures.chunks(nx).enumerate() {
            assert!(rows.iter().all(|t| (t - flow * resistance[z]).abs() < 1e-6));
        }
    }

    #[test]
    fn sinusoidal_section_converges_at_second_order() {
        let solve = |n| {
            let spacing = 1000.0 / (n - 1) as f64;
            let grid = Grid {
                nx: n,
                nz: n,
                dx: spacing,
                dz: spacing,
                k: vec![2.5; n * n],
                a: vec![0.0; n * n],
                surface: (0..n)
                    .map(|x| 20.0 * (PI * x as f64 / (n - 1) as f64).sin())
                    .collect(),
                base: vec![0.0; n],
                sides: Some([vec![0.0; n], vec![0.0; n]]),
            };
            let (temperatures, _, _) = grid.solve().unwrap();
            let expected = 20.0 * (PI * 0.5).sinh() / PI.sinh();
            (temperatures[(n / 2) * n + n / 2] - expected).abs()
        };
        let coarse = solve(17);
        let fine = solve(33);
        assert!(coarse / fine > 3.9 && fine < 0.01, "{coarse} {fine}");
    }
}
