//! Read local observations and approve replayable scientific studies.

mod analysis;
pub(crate) mod claims;
mod hypotheses;

pub(crate) use analysis::analyze;
pub(crate) use hypotheses::{COMPARISON, age_prediction, orogenic, preview_suite};

use super::{
    SIMULATION_TOLERANCE, bind, create, difference, pack_pins, reopen, setup_body, verify_pack_pins,
};
use crate::data::Body;
use crate::experiment::{Coordinate, field, fields, label, locate, number};
use crate::geometry::Vec3;
use crate::json::{self, Value};
use crate::metapelite::coupled;
use crate::packs::{Dataset, Kind, Layer, Pack, sha256_hex};
use crate::scalar_math::ScalarMath;
use std::io::Write as _;
use std::path::Path;

const PLAN: &str = "palikoi-study-plan/1";
const LEGACY_PLAN: &str = "mantlume-study-plan/1";
pub(crate) const RECEIPT: &str = "palikoi-study-receipt/1";
pub(crate) const LEGACY_RECEIPT: &str = "mantlume-study-receipt/1";
pub(crate) const OBSERVATIONS: &str = "palikoi-study-observations/2";
pub(crate) const OBSERVATIONS_V1: &str = "palikoi-study-observations/1";
pub(crate) const LEGACY_OBSERVATIONS: &str = "mantlume-study-observations/1";
const WATER: &str = "h2o_g_per_100g_dry";
const PHASE_THRESHOLD_WT_PERCENT: f64 = 0.10;
const MAX_RECORDS: usize = 64;

pub(crate) struct Sensitivity {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) section: &'static str,
    pub(crate) units: &'static str,
    adapter: &'static str,
    pub(crate) min: f64,
    pub(crate) max: f64,
}

pub(crate) const SENSITIVITIES: &[Sensitivity] = &[
    Sensitivity {
        key: WATER,
        label: "Retained water",
        section: "conditions",
        units: "g per 100 g dry oxides",
        adapter: "coupled-metapelite-water-sensitivity/1",
        min: 0.0,
        max: 25.0,
    },
    Sensitivity {
        key: "fe3_fraction",
        label: "Ferric iron fraction",
        section: "conditions",
        units: "mol ferric Fe per mol total Fe",
        adapter: "coupled-metapelite-ferric-iron-sensitivity/1",
        min: 0.0,
        max: 1.0,
    },
    Sensitivity {
        key: "fluid_rate_per_myr",
        label: "Fluid escape rate",
        section: "extraction",
        units: "Myr⁻¹",
        adapter: "coupled-metapelite-fluid-escape-sensitivity/1",
        min: 0.0,
        max: 100.0,
    },
    Sensitivity {
        key: "melt_rate_per_myr",
        label: "Melt escape rate",
        section: "extraction",
        units: "Myr⁻¹",
        adapter: "coupled-metapelite-melt-escape-sensitivity/1",
        min: 0.0,
        max: 100.0,
    },
    Sensitivity {
        key: "base_temperature_c",
        label: "Basal boundary temperature",
        section: "thermal_column",
        units: "°C",
        adapter: "coupled-metapelite-basal-temperature-sensitivity/1",
        min: 80.0,
        max: 1600.0,
    },
];

impl Sensitivity {
    fn explicit_baseline(&self, experiment: &Value) -> Result<f64, String> {
        number(field(experiment, self.section)?, self.key)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn saved_baseline(&self, verified_project: &Value) -> Result<f64, String> {
        if self.key == "fe3_fraction" {
            let simulated = field(verified_project, "simulation")?;
            return number(field(simulated, "bulk_preparation")?, "input_fe3_fraction");
        }
        self.explicit_baseline(field(field(verified_project, "setup")?, "experiment")?)
    }
}

pub(crate) fn sensitivity(key: &str) -> Result<&'static Sensitivity, String> {
    SENSITIVITIES
        .iter()
        .find(|input| input.key == key)
        .ok_or_else(|| {
            let supported: Vec<_> = SENSITIVITIES.iter().map(|input| input.key).collect();
            format!(
                "Unknown study input {key}. Choose {}.",
                supported.join(", ")
            )
        })
}

pub(crate) const ANALYSIS: &str = analysis::FORMAT;

pub(crate) fn text<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object
        .get(key)?
        .text()
        .filter(|value| !value.trim().is_empty())
}

pub(crate) fn rows<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    match object.get(key) {
        Some(Value::Array(rows)) => rows,
        _ => &[],
    }
}

pub(crate) fn digest(value: &Value) -> String {
    sha256_hex(value.encode().as_bytes())
}

pub(crate) fn location(site: Coordinate) -> Value {
    Value::object([
        ("latitude", site.lat.into()),
        ("longitude", site.lon.into()),
    ])
}

pub(crate) fn read(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    read_edition(request, installed, OBSERVATIONS)
}

fn read_edition(request: &Value, installed: &[&Pack], edition: &str) -> Result<Value, String> {
    fields(request, "study location", &["body", "site", "radius_km"])?;
    let name = label(request, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("Unknown atlas body {name}."))?;
    let site = locate(field(request, "site")?)?;
    let radius_km = request
        .get("radius_km")
        .map(|_| number(request, "radius_km"))
        .transpose()?
        .unwrap_or(25.0);
    if !(0.001..=500.0).contains(&radius_km) {
        return Err("Choose a study radius from 1 m through 500 km.".into());
    }
    observe_edition(body, site, radius_km, installed, edition)
}

#[cfg(target_os = "macos")]
pub(crate) fn observe(
    body: Body,
    site: Coordinate,
    radius_km: f64,
    installed: &[&Pack],
) -> Result<Value, String> {
    observe_edition(body, site, radius_km, installed, OBSERVATIONS)
}

fn observe_edition(
    body: Body,
    site: Coordinate,
    radius_km: f64,
    installed: &[&Pack],
    edition: &str,
) -> Result<Value, String> {
    let mut packs = installed
        .iter()
        .filter(|pack| pack.body == body)
        .copied()
        .collect::<Vec<_>>();
    packs.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
    let views = super::paper_evidence::windows(site, radius_km * 1000.0 / body.map_radius_m());
    let site_vector = Vec3::from_geo(site.lat, site.lon);
    let mut layers = Vec::new();
    for pack in packs {
        for layer in &pack.layers {
            let (status, total, mut records) = match layer.dataset()? {
                Dataset::Vector(vector) if vector.kind == Kind::Points => {
                    let mut matches = vector
                        .visible(&views)
                        .into_iter()
                        .filter_map(|feature| {
                            let (distance, lon, lat) = feature
                                .parts
                                .iter()
                                .flat_map(|part| vector.coordinates(part))
                                .map(|(lon, lat)| {
                                    let p = Vec3::from_geo(lat, lon);
                                    let angle =
                                        site_vector.cross(p).norm().atan2(site_vector.dot(p));
                                    (body.map_radius_m() * angle, lon, lat)
                                })
                                .min_by(|a, b| a.0.total_cmp(&b.0))?;
                            (distance <= radius_km * 1000.0)
                                .then_some((distance, feature, lon, lat))
                        })
                        .collect::<Vec<_>>();
                    matches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
                    let total = matches.len();
                    let records = matches
                        .into_iter()
                        .take(MAX_RECORDS)
                        .map(|(distance, feature, lon, lat)| {
                            record(
                                layer,
                                vector.properties(feature),
                                Coordinate { lat, lon },
                                "proposed-proximity",
                                Some(distance),
                            )
                        })
                        .collect();
                    (
                        if total > 0 {
                            "records"
                        } else {
                            "no-points-in-radius"
                        },
                        total,
                        records,
                    )
                }
                Dataset::Vector(vector) if vector.kind == Kind::Areas => {
                    let matches = vector.containing(site.lat, site.lon).collect::<Vec<_>>();
                    let total = matches.len();
                    let records = matches
                        .into_iter()
                        .take(MAX_RECORDS)
                        .map(|feature| {
                            record(
                                layer,
                                vector.properties(feature),
                                site,
                                "map-containment",
                                None,
                            )
                        })
                        .collect();
                    (
                        if total > 0 {
                            "records"
                        } else {
                            "outside-mapped-polygons"
                        },
                        total,
                        records,
                    )
                }
                Dataset::Vector(vector) => {
                    // Limit this local planar distance to small distances. Use metric
                    // point radii independently of whether a trace is near the cursor.
                    let degrees = (radius_km.min(10.0) * 1000.0 / body.map_radius_m()).to_degrees();
                    let records: Vec<_> = vector
                        .nearest(site.lat, site.lon, degrees, ScalarMath::Portable)
                        .map(|(feature, distance)| {
                            record(
                                layer,
                                vector.properties(feature),
                                site,
                                "proposed-nearest-trace",
                                Some(distance.to_radians() * body.map_radius_m()),
                            )
                        })
                        .into_iter()
                        .collect();
                    (
                        if records.is_empty() {
                            "no-nearby-trace"
                        } else {
                            "records"
                        },
                        records.len(),
                        records,
                    )
                }
                Dataset::Grid(grid) => match grid.cell(site.lat, site.lon) {
                    Some(cell) => {
                        let value = cell.value.map_or(Value::Null, Value::Number);
                        let sample = Value::object([
                            ("id", format!("{}:{}", cell.column, cell.row).into()),
                            ("kind", "grid-cell".into()),
                            ("role", "mapped-context".into()),
                            ("location", location(site)),
                            ("value", value.clone()),
                            ("units", grid.units.as_str().into()),
                            ("vertical_reference", grid.datum.as_str().into()),
                            ("column", (cell.column as f64).into()),
                            ("row", (cell.row as f64).into()),
                            ("uncertainty", Value::Null),
                        ]);
                        (
                            if value == Value::Null {
                                "no-data-cell"
                            } else {
                                "records"
                            },
                            1,
                            vec![sample],
                        )
                    }
                    None => ("outside-grid-footprint", 0, Vec::new()),
                },
            };
            if edition == OBSERVATIONS {
                for record in &mut records {
                    if text(record, "kind") == Some("assay") {
                        let id = label(record, "id")?;
                        let attributes = field(field(record, "record")?, "attributes")?;
                        let quality = crate::qa::assay_screen(id, attributes)?;
                        if let Value::Object(fields) = record {
                            fields.insert("data_quality".into(), quality);
                        }
                    }
                }
            }
            layers.push(Value::object([
                ("source", source(pack, layer)?),
                ("status", status.into()),
                ("record_count", (total as f64).into()),
                ("records", Value::Array(records)),
            ]));
        }
    }
    let interpretation = regional_correlation(&layers);
    Ok(Value::object([
        ("format", edition.into()),
        ("body", body.name().into()),
        ("site", location(site)),
        ("radius_km", radius_km.into()),
        ("layers", Value::Array(layers)),
        ("interpretation", interpretation),
    ]))
}

fn source(pack: &Pack, layer: &Layer) -> Result<Value, String> {
    Ok(Value::object([
        ("pack", pack.id.as_str().into()),
        ("version", pack.version.as_str().into()),
        ("manifest_sha256", pack.manifest_sha256().into()),
        ("layer_sha256", layer.digest()?.into()),
        ("layer", layer.metadata()?),
    ]))
}

#[derive(Clone, Copy)]
struct Age {
    older: f64,
    younger: f64,
}

impl Age {
    fn new(older: f64, younger: f64) -> Option<Self> {
        (0.0 <= younger && younger <= older && older <= crate::timescale::chart().oldest_ma)
            .then_some(Self { older, younger })
    }

    fn read(value: &Value) -> Option<Self> {
        Self::new(
            value.get("older_ma")?.number()?,
            value.get("younger_ma")?.number()?,
        )
    }

    fn intersect(self, other: Self) -> Option<Self> {
        Self::new(self.older.min(other.older), self.younger.max(other.younger))
    }

    fn json(self) -> Value {
        Value::object([
            ("older_ma", self.older.into()),
            ("younger_ma", self.younger.into()),
        ])
    }
}

fn record(
    layer: &Layer,
    raw: Value,
    site: Coordinate,
    relation: &str,
    distance: Option<f64>,
) -> Value {
    let attributes = raw.get("attributes").unwrap_or(&Value::Null);
    let original = attributes.get("original").unwrap_or(&Value::Null);
    let assay = attributes.get("assay").unwrap_or(&Value::Null);
    let (kind, role, units, value, uncertainty, method) =
        if let Some(measurement) = assay.get("measurements") {
            (
                "assay",
                "observed-assay",
                text(measurement, "units"),
                measurement.get("values").cloned().unwrap_or(Value::Null),
                assay.get("uncertainty").cloned().unwrap_or(Value::Null),
                text(assay, "analysis_method"),
            )
        } else if layer.source_url == "https://doi.org/10.5880/fidgeo.2024.014"
            && text(original, "units") == Some("mW/m²")
            && original.get("q").and_then(Value::number).is_some()
        {
            (
                "heat-flow",
                "present-day-observation",
                Some("mW/m²"),
                original.get("q").cloned().unwrap_or(Value::Null),
                original
                    .get("q_uncertainty")
                    .cloned()
                    .unwrap_or(Value::Null),
                text(original, "measurement_method"),
            )
        } else if layer.record_schema.as_deref() == Some(crate::packs::public_data::FOSSIL_SCHEMA) {
            (
                "fossil-collection",
                "observed-collection",
                None,
                Value::Null,
                Value::Null,
                None,
            )
        } else if layer.record_schema.as_deref() == Some("mantlume-geochronology/1") {
            (
                "apparent-age",
                "context",
                Some("Ma"),
                original.get("age_ma").cloned().unwrap_or(Value::Null),
                original
                    .get("uncertainty_2sigma_ma")
                    .cloned()
                    .unwrap_or(Value::Null),
                text(original, "method"),
            )
        } else if relation == "map-containment" {
            (
                "polygon",
                "mapped-context",
                None,
                Value::Null,
                Value::Null,
                None,
            )
        } else if relation == "proposed-nearest-trace" {
            (
                "line",
                "mapped-context",
                None,
                Value::Null,
                Value::Null,
                None,
            )
        } else {
            ("point", "context", None, Value::Null, Value::Null, None)
        };
    let age = original
        .get("age_range")
        .and_then(Age::read)
        .or_else(|| {
            (layer
                .source_url
                .contains("www.bgs.ac.uk/datasets/bgs-geology-625k")
                && relation == "map-containment")
                .then(|| {
                    Age::new(
                        original.get("MAX_TIME_Y")?.number()? / 1e6,
                        original.get("MIN_TIME_Y")?.number()? / 1e6,
                    )
                })
                .flatten()
        })
        .or_else(|| {
            if kind != "apparent-age" {
                return None;
            }
            let age = value.number()?;
            let margin = uncertainty.number().filter(|margin| *margin >= 0.0)?;
            Age::new(age + margin, age - margin)
        });
    let id = text(assay, "sample_id")
        .or_else(|| text(original, "igsn"))
        .or_else(|| text(original, "ID"))
        .or_else(|| text(original, "collection_id"))
        .or_else(|| text(original, "registration"))
        .or_else(|| text(original, "event_id"))
        .or_else(|| text(original, "sample_id"))
        .or_else(|| text(attributes, "code"))
        .map_or_else(
            || {
                raw.get("feature_id")
                    .and_then(Value::number)
                    .map_or(String::new(), |id| format!("{id:.0}"))
            },
            str::to_owned,
        );
    let citation = text(original, "source_record_url")
        .or_else(|| text(original, "citation_url"))
        .unwrap_or(&layer.source_url);
    let canonical_flux = if kind == "heat-flow" {
        Value::object([
            ("units", "W/m²".into()),
            (
                "value",
                value.number().map_or(Value::Null, |v| (v / 1000.0).into()),
            ),
            (
                "uncertainty_as_reported",
                uncertainty
                    .number()
                    .map_or(Value::Null, |v| (v / 1000.0).into()),
            ),
            ("conversion", "Divide original mW/m² by 1000.".into()),
            ("epoch", "present-day heat flow".into()),
            (
                "missing_inputs_for_conductive_profile",
                Value::Array(
                    [
                        "registered depth and temperature",
                        "in-situ conductivity profile",
                        "boundary conditions",
                    ]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
                ),
            ),
        ])
    } else {
        Value::Null
    };
    Value::object([
        ("id", id.into()),
        (
            "feature_id",
            raw.get("feature_id").cloned().unwrap_or(Value::Null),
        ),
        ("kind", kind.into()),
        ("role", role.into()),
        (
            "label",
            text(attributes, "label").unwrap_or(&layer.title).into(),
        ),
        ("citation_url", citation.into()),
        ("location", location(site)),
        (
            "position_accuracy_m",
            original
                .get("horizontal_accuracy_m")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        (
            "position_resolution_m",
            original
                .get("location_grid_resolution_m")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        ("method", method.map_or(Value::Null, Value::from)),
        ("vertical_reference", Value::Null),
        ("age", age.map_or(Value::Null, Age::json)),
        (
            "utc_epoch_ms",
            original.get("utc_epoch_ms").cloned().unwrap_or(Value::Null),
        ),
        ("relation", relation.into()),
        (
            "distance_m",
            distance.map_or(Value::Null, |d| ((d * 1000.0).round() / 1000.0).into()),
        ),
        ("boundary_uncertainty_m", Value::Null),
        ("units", units.map_or(Value::Null, Value::from)),
        ("value", value),
        ("uncertainty", uncertainty),
        (
            "uncertainty_basis",
            if kind == "apparent-age" {
                "reported 2σ".into()
            } else {
                Value::Null
            },
        ),
        ("canonical_heat_flux", canonical_flux),
        ("record", raw),
    ])
}

fn regional_correlation(layers: &[Value]) -> Value {
    // Containment is evaluated at the collection coordinate only when it
    // is also the selected anchor. Nearby collections are separate objects.
    let local = layers.iter().flat_map(|layer| {
        rows(layer, "records")
            .iter()
            .map(move |record| (layer, record))
    });
    let proposals = local.clone()
        .filter(|(_, row)| text(row, "kind") == Some("fossil-collection")
            && row.get("distance_m").and_then(Value::number) == Some(0.0))
        .flat_map(|(collection_layer, collection)| {
            local.clone().filter_map(move |(map_layer, polygon)| {
                if text(polygon, "kind") != Some("polygon") {
                    return None;
                }
                let a = Age::read(collection.get("age")?)?;
                let b = Age::read(polygon.get("age")?)?;
                let overlap = a.intersect(b);
                Some(Value::object([
                    ("collection_id", field(collection, "id").ok()?.clone()),
                    ("collection_source", field(collection_layer, "source").ok()?.clone()),
                    ("polygon_id", field(polygon, "id").ok()?.clone()),
                    ("polygon_feature_id", field(polygon, "feature_id").ok()?.clone()),
                    ("polygon_source", field(map_layer, "source").ok()?.clone()),
                    ("collection_age_ma", a.json()),
                    ("map_age_ma", b.json()),
                    ("overlap_ma", overlap.map_or(Value::Null, Age::json)),
                    ("status", if overlap.is_some() { "regional-candidate" } else { "age-mismatch" }.into()),
                    ("display_chart_edition", crate::timescale::chart().edition().into()),
                    ("reason", "Published point containment and source interval comparison. A measured stratigraphic section and collection precision are required for a bed assignment.".into()),
                ]))
            })
        })
        .take(MAX_RECORDS)
        .collect();
    Value::Array(proposals)
}

fn preview(
    project: &Value,
    input: &Sensitivity,
    proposed: f64,
    installed: &[&Pack],
    edition: &str,
) -> Result<Value, String> {
    if !(input.min..=input.max).contains(&proposed) {
        return Err(format!(
            "{} must be in {}–{} {}.",
            input.label, input.min, input.max, input.units
        ));
    }
    let setup = field(project, "setup")?;
    let body = setup_body(setup)?;
    let experiment = field(setup, "experiment")?;
    if label(experiment, "format")? != coupled::FORMAT {
        return Err("This study adapter requires a saved coupled metapelite transect.".into());
    }
    if label(project, "format")? != super::FORMAT {
        return Err(
            "Migrate this project to a pack-pinned edition before previewing a study run.".into(),
        );
    }
    let pins = pack_pins(setup, body, installed)?;
    verify_pack_pins(field(project, "pack_pins")?, &pins)?;
    let bindings = bind(setup, body, installed)?;
    for (key, actual) in [
        ("assay", &bindings.assay),
        ("formation", &bindings.formation),
    ] {
        if difference(project.get(key), Some(actual), 0.0).is_some() {
            return Err(format!(
                "The saved {key} differs from the installed source record."
            ));
        }
    }
    let assay = field(
        field(field(&bindings.assay, "record")?, "attributes")?,
        "assay",
    )?;
    let conditions = field(experiment, "conditions")?;
    let baseline = if input.key == "fe3_fraction" {
        crate::metapelite::initial_ferric_fraction(&bindings.request)?
    } else {
        input.explicit_baseline(experiment)?
    };
    let context = experiment
        .get("evidence")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let observed = flags(project);
    let mut fixed = vec![
        ("conditions", conditions.clone()),
        (
            "burial_history",
            field(experiment, "burial_history")?.clone(),
        ),
        (
            "thermal_column",
            field(experiment, "thermal_column")?.clone(),
        ),
        ("overburden", field(experiment, "overburden")?.clone()),
        ("extraction", field(experiment, "extraction")?.clone()),
    ];
    if experiment.get("coupled_model").and_then(Value::text) == Some(coupled::ENERGETIC_MODEL) {
        for key in ["thermal_coupling", "fractionation"] {
            fixed.push((key, experiment.get(key).cloned().unwrap_or(Value::Null)));
        }
    }
    Ok(Value::object([
        ("format", edition.into()),
        ("adapter", input.adapter.into()),
        ("question", "Explain this specimen's mineral assemblage.".into()),
        ("project_sha256", digest(project).into()),
        ("pack_pins", pins),
        ("observed_input", Value::object([
            ("identity", field(assay, "sample_id")?.clone()),
            ("role", "observed-model-input".into()),
            ("join", "exact selected assay identity in the pinned publisher layer".into()),
            ("kind", "whole-rock-oxides".into()),
            ("units", "wt_percent".into()),
            ("source", field(&bindings.assay, "source")?.clone()),
            ("assay", assay.clone()),
        ])),
        ("validation_observation", Value::object([
            ("role", "assemblage-presence-comparison".into()),
            ("observed_codes", Value::Array(observed.into_iter().map(|(flag, _)| flag.into()).collect())),
            ("mode_uncertainty", Value::Null),
            ("threshold_wt_percent_of_modeled_wet_bulk", PHASE_THRESHOLD_WT_PERCENT.into()),
        ])),
        ("context", Value::object([
            ("formation", bindings.formation),
            ("regional_observations", context),
            ("spatial_join_policy", "A map overlap or a nearby point remains context. Site flux, fossil ages and spectral classes cannot supply this bulk composition.".into()),
        ])),
        ("change", Value::object([
            ("input", input.key.into()),
            ("role", "scenario-assumption".into()),
            ("units", input.units.into()),
            ("baseline", baseline.into()),
            ("proposed", proposed.into()),
        ])),
        ("fixed_assumptions", Value::object(fixed)),
        ("model_identity", Value::object([
            ("request_format", coupled::FORMAT.into()),
            ("coupled", field(field(project, "simulation")?, "model")?.clone()),
            ("equilibrium", field(field(project, "simulation")?, "equilibrium_model")?.clone()),
            ("thermal", field(field(project, "simulation")?, "thermal_method")?.clone()),
            ("relative_replay_tolerance", SIMULATION_TOLERANCE.into()),
        ])),
        ("outputs", Value::Array(["baseline and revised projects", "peak assemblage comparison", "mass closure", "source citations"]
            .into_iter().map(Value::from).collect())),
    ]))
}

fn flags(project: &Value) -> Vec<(&'static str, &'static str)> {
    // This adapter only compares explicit presence symbols for known phase
    // families. An unreported flag or a missing source table stays unknown.
    let Some(raw) = project
        .get("assay")
        .and_then(|assay| assay.get("record"))
        .and_then(|record| record.get("attributes"))
        .and_then(|attributes| attributes.get("original"))
        .and_then(|original| original.get("assemblage_source_flags"))
        .and_then(|flags| flags.text().and_then(|raw| json::parse(raw).ok()))
    else {
        return Vec::new();
    };
    [
        ("Ms", "mu"),
        ("Bt", "bi"),
        ("And", "and"),
        ("St", "st"),
        ("Grt", "g"),
        ("Sil", "sill"),
    ]
    .into_iter()
    .filter(|(original, _)| text(&raw, original) == Some("x"))
    .collect()
}

pub(crate) fn peak(project: &Value) -> Result<Value, String> {
    let simulation = field(project, "simulation")?;
    let peak = rows(simulation, "frames")
        .iter()
        .enumerate()
        .filter_map(|(index, frame)| Some((index, frame, number(frame, "temperature_c").ok()?)))
        .max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)))
        .ok_or("No modeled temperatures were recorded.")?;
    let phases = rows(peak.1, "phases");
    let matches = flags(project)
        .into_iter()
        .map(|(flag, code)| {
            let predicted = phases
                .iter()
                .find(|phase| text(phase, "code") == Some(code))
                .and_then(|phase| phase.get("wt_percent"))
                .and_then(Value::number)
                .unwrap_or(0.0);
            Value::object([
                ("observed_flag", flag.into()),
                ("modeled_phase_code", code.into()),
                ("modeled_wt_percent", predicted.into()),
                (
                    "above_threshold",
                    Value::Bool(predicted >= PHASE_THRESHOLD_WT_PERCENT),
                ),
                ("observed_mode", Value::Null),
            ])
        })
        .collect();
    let mut fields = vec![
        ("frame_index", (peak.0 as f64).into()),
        ("temperature_c", peak.2.into()),
        ("pressure_gpa", field(peak.1, "pressure_gpa")?.clone()),
        ("age_ma", field(peak.1, "age_ma")?.clone()),
        ("depth_km", field(peak.1, "depth_km")?.clone()),
        ("equilibrium", field(peak.1, "equilibrium")?.clone()),
        ("observed_presence", Value::Array(matches)),
        (
            "maximum_inventory_residual_kg",
            field(simulation, "maximum_inventory_residual_kg")?.clone(),
        ),
    ];
    if text(simulation, "model") == Some(coupled::ENERGETIC_MODEL) {
        let inventory = field(peak.1, "inventory_after_extraction")?;
        fields.extend([
            (
                "peak_sequestered_core_kg",
                field(inventory, "total_sequestered_core_kg")?.clone(),
            ),
            (
                "maximum_thermal_energy_residual_j_m2",
                field(simulation, "maximum_thermal_energy_residual_j_m2")?.clone(),
            ),
        ]);
    }
    Ok(Value::object(fields))
}

pub(crate) fn execute(
    project: &Value,
    plan: &Value,
    approved_sha256: &str,
    installed: &[&Pack],
) -> Result<Value, String> {
    if text(plan, "format") == Some(hypotheses::PREVIEW) {
        return hypotheses::execute(project, plan, approved_sha256, installed);
    }
    execute_edition(project, plan, approved_sha256, installed, None)
}

fn execute_edition(
    project: &Value,
    plan: &Value,
    approved_sha256: &str,
    installed: &[&Pack],
    recorded_version: Option<&str>,
) -> Result<Value, String> {
    if approved_sha256 != digest(plan) {
        return Err("Approve the SHA-256 of the exact study preview before execution.".into());
    }
    let change = field(plan, "change")?;
    let input = sensitivity(label(change, "input")?)?;
    let proposed = number(change, "proposed")?;
    let edition = label(plan, "format")?;
    let receipt_format = match edition {
        PLAN => RECEIPT,
        LEGACY_PLAN if input.key == WATER => LEGACY_RECEIPT,
        _ => return Err(format!("Use a {PLAN} preview for this study input.")),
    };
    if preview(project, input, proposed, installed, edition)? != *plan {
        return Err(
            "The preview differs from the current project or pinned inputs. Review a new preview."
                .into(),
        );
    }
    let baseline = reopen(project, installed)?;
    let mut revised_setup = field(&baseline, "setup")?.clone();
    let Value::Object(setup) = &mut revised_setup else {
        return Err("Expected a project setup.".into());
    };
    let Some(Value::Object(experiment)) = setup.get_mut("experiment") else {
        return Err("Expected a project experiment.".into());
    };
    if edition == PLAN {
        let method = crate::metapelite::METHOD_FIELD;
        let saved_method = field(field(&baseline, "simulation")?, method)?;
        experiment.insert(method.into(), saved_method.clone());
    }
    let Some(Value::Object(section)) = experiment.get_mut(input.section) else {
        return Err(format!("Expected model section {}.", input.section));
    };
    section.insert(input.key.into(), proposed.into());
    let mut revised = create(&revised_setup, installed)?;
    if let Some(version) = recorded_version {
        // The receipt also pins the recorded app version inside the result.
        // Use the current solver and restore that metadata before hashing.
        let Value::Object(fields) = &mut revised else {
            return Err("Expected a revised project object.".into());
        };
        let Some(Value::Object(simulation)) = fields.get_mut("simulation") else {
            return Err("Expected a revised simulation object.".into());
        };
        simulation.insert("app_version".into(), version.into());
    }
    let comparison = Value::object([("baseline", peak(&baseline)?), ("revised", peak(&revised)?)]);
    Ok(Value::object([
        ("format", receipt_format.into()),
        ("approved_plan_sha256", approved_sha256.into()),
        ("plan", plan.clone()),
        ("original_project", project.clone()),
        ("revised_project_sha256", digest(&revised).into()),
        ("revised_project", revised),
        ("comparison", comparison),
    ]))
}

pub(crate) fn approval_preview(
    project: &Value,
    water: f64,
    installed: &[&Pack],
) -> Result<Value, String> {
    approval_preview_for(project, WATER, water, installed)
}

pub(crate) fn approval_preview_for(
    project: &Value,
    key: &str,
    proposed: f64,
    installed: &[&Pack],
) -> Result<Value, String> {
    let plan = preview(project, sensitivity(key)?, proposed, installed, PLAN)?;
    Ok(Value::object([
        ("plan_sha256", digest(&plan).into()),
        ("plan", plan),
    ]))
}

pub(crate) fn replay(receipt: &Value, installed: &[&Pack]) -> Result<Value, String> {
    if let Some(output) = crate::research::replay(receipt, installed)? {
        return Ok(output);
    }
    match label(receipt, "format")? {
        COMPARISON => return hypotheses::replay(receipt, installed),
        hypotheses::OROGENIC => return hypotheses::replay_orogenic(receipt, installed),
        crate::stratigraphy::paleobio::FORMAT => {
            let rebuilt =
                crate::stratigraphy::paleobio::run(field(receipt, "request")?, installed)?;
            if rebuilt.get("request_sha256") != receipt.get("request_sha256")
                || rebuilt.get("result") != receipt.get("result")
            {
                return Err("The paleobiogeography report differs from pinned replay.".into());
            }
            return Ok(rebuilt);
        }
        edition @ (OBSERVATIONS | OBSERVATIONS_V1 | LEGACY_OBSERVATIONS) => {
            return replay_observations(receipt, installed, edition);
        }
        RECEIPT | LEGACY_RECEIPT => {}
        analysis::FORMAT => return analysis::replay(receipt, installed),
        _ => {
            return Err(format!(
                "Use a {RECEIPT}, {OBSERVATIONS}, or {} document.",
                analysis::FORMAT
            ));
        }
    }
    let archived_simulation = field(field(receipt, "revised_project")?, "simulation")?;
    let rebuilt = execute_edition(
        field(receipt, "original_project")?,
        field(receipt, "plan")?,
        label(receipt, "approved_plan_sha256")?,
        installed,
        Some(label(archived_simulation, "app_version")?),
    )?;
    if let Some(path) = difference(Some(receipt), Some(&rebuilt), 0.0) {
        return Err(format!("Study receipt differs from replay at {path}."));
    }
    Ok(rebuilt)
}

fn replay_observations(saved: &Value, installed: &[&Pack], edition: &str) -> Result<Value, String> {
    let selections = crate::experiment::list(field(saved, "layers")?, "study layers", 0, 1024)?;
    let mut pinned = std::collections::BTreeMap::new();
    for layer in selections {
        let source = field(layer, "source")?;
        let id = label(source, "pack")?;
        let version = label(source, "version")?;
        let expected = label(source, "manifest_sha256")?;
        let manifest = pinned.entry((id, version)).or_insert_with(|| {
            installed
                .iter()
                .copied()
                .find(|pack| pack.id == id && pack.version == version)
        });
        let pack = manifest.ok_or_else(|| format!("Install atlas pack {id} version {version}."))?;
        if pack.manifest_sha256() != expected {
            return Err(format!(
                "Atlas pack {id} version {version} differs from the saved study manifest."
            ));
        }
    }
    let query = Value::object([
        ("body", field(saved, "body")?.clone()),
        ("site", field(saved, "site")?.clone()),
        ("radius_km", field(saved, "radius_km")?.clone()),
    ]);
    let packs = pinned.into_values().flatten().collect::<Vec<_>>();
    let rebuilt = read_edition(&query, &packs, edition)?;
    if let Some(path) = difference(Some(saved), Some(&rebuilt), 0.0) {
        return Err(format!("Study observations differ from replay at {path}."));
    }
    Ok(rebuilt)
}

pub(crate) fn save(path: &Path, value: &Value) -> Result<(), String> {
    crate::export::atomic_create(path, |out| writeln!(out, "{}", value.encode()))
        .map_err(|error| format!("Save {}: {error}", path.display()))
}
