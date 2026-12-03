//! Project observed core runs and separately interpreted depth picks onto an Earth section.

use super::{Dataset, Kind, Layer, Pack, point_import::PointFile, profile, sha256_hex};
use crate::data::Body;
use crate::experiment::{Coordinate, field, label, number};
use crate::export::csv_text;
use crate::geometry::Vec3;
use crate::json::Value;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

pub(crate) const PACK_ID: &str = "earth-iodp313-new-jersey";
pub(crate) const LAYER_ID: &str = "borehole-logs";
pub(crate) const SCHEMA: &str = "mantlume-iodp313-logs/1";
pub(crate) const INDEX_SCHEMA: &str = "mantlume-bgs-sobi-index/1";
pub(crate) const INDEX_DEPTH: &str = "Reported borehole length in metres from the borehole start; collar elevation and inclination are unspecified";
pub(crate) const SECTION_FORMAT: &str = "mantlume-subsurface-section/1";
const ALGORITHM: &str = "spherical-great-circle-borehole-columns/1";
pub(crate) const LICENSE: &str = "CC BY 3.0 · https://creativecommons.org/licenses/by/3.0/";
pub(crate) const PORTAL: &str = "https://iodp.pangaea.de/front_content.php?idcat=313";
const CORE_DEPTH: &str = "CSF-A · metres below local seafloor";
const PICK_DEPTH: &str = "Publisher actual-depth field · metres below local seafloor";
const CORE_FIELDS: [&str; 8] = [
    "Sample label",
    "Top [mbsf]",
    "Drilled [m]",
    "Cum Offset [m]",
    "Recovery [m]",
    "Recovery [%]",
    "Date/time end",
    "Comment",
];
const PICKS_FIELD: &str = "Depth comm (Actual depth (mbsf))";
const BOUNDARY_FIELD: &str = "Bound descr (Seismic sequence boundaries)";
type PublisherTable = (u32, &'static str);
const SNAPSHOT: [(PublisherTable, PublisherTable); 3] = [
    (
        (753971, include_str!("../../assets/iodp313/753971.tab")),
        (761245, include_str!("../../assets/iodp313/761245.tab")),
    ),
    (
        (753972, include_str!("../../assets/iodp313/753972.tab")),
        (757360, include_str!("../../assets/iodp313/757360.tab")),
    ),
    (
        (753973, include_str!("../../assets/iodp313/753973.tab")),
        (761248, include_str!("../../assets/iodp313/761248.tab")),
    ),
];

#[derive(Clone)]
struct Table {
    value: Value,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    fn read(value: &Value) -> Result<Self, String> {
        let headers = strings(field(value, "headers")?)?;
        let rows = array(field(value, "rows")?)?
            .iter()
            .map(strings)
            .collect::<Result<Vec<_>, _>>()?;
        if headers.is_empty()
            || rows.is_empty()
            || rows.iter().any(|row| row.len() != headers.len())
        {
            return Err("Each borehole table row must match its publisher headers.".into());
        }
        let digest = label(value, "sha256")?;
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || !label(value, "url")?.starts_with("https://doi.org/10.1594/PANGAEA.")
        {
            return Err("Borehole tables require a PANGAEA DOI link and a SHA-256 digest.".into());
        }
        label(value, "citation")?;
        Ok(Self {
            value: value.clone(),
            headers,
            rows,
        })
    }

    fn column(&self, name: &str) -> Result<usize, String> {
        self.headers
            .iter()
            .position(|header| header == name)
            .ok_or_else(|| format!("Missing publisher field {name}."))
    }

    fn text(&self, key: &str) -> &str {
        self.value
            .get(key)
            .and_then(Value::text)
            .expect("validated table provenance")
    }

    #[cfg(target_os = "macos")]
    fn describe(&self, index: usize) -> String {
        let mut out = format!("{} · data row {}\n", self.text("url"), index + 1);
        for (header, cell) in self.headers.iter().zip(&self.rows[index]) {
            if !cell.is_empty() {
                let _ = writeln!(out, "{header}  {cell}");
            }
        }
        out
    }

    fn observation(&self, index: usize) -> Value {
        Value::Array(
            self.rows[index]
                .iter()
                .map(|cell| cell.as_str().into())
                .collect(),
        )
    }
}

fn array(value: &Value) -> Result<&[Value], String> {
    match value {
        Value::Array(list) => Ok(list),
        _ => Err("Borehole table cells must be in arrays.".into()),
    }
}

fn strings(value: &Value) -> Result<Vec<String>, String> {
    array(value)?
        .iter()
        .map(|cell| {
            cell.text()
                .map(str::to_owned)
                .ok_or("Original borehole cells must be text.".into())
        })
        .collect()
}

fn publisher_table(id: u32, raw: &str) -> Result<(Value, &str), String> {
    let (metadata, contents) = raw.split_once("*/\n").ok_or("Missing PANGAEA header.")?;
    let mut lines = contents.lines();
    let headers = lines.next().ok_or("Missing PANGAEA table.")?;
    let row = |line: &str| Value::Array(line.split('\t').map(Value::from).collect());
    let url = format!("https://doi.org/10.1594/PANGAEA.{id}");
    let metadata_field = |prefix: &str| {
        metadata
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .ok_or_else(|| format!("PANGAEA {id} is missing {prefix}"))
    };
    let citation = metadata_field("Citation:\t")?;
    let event = metadata_field("Event(s):\t")?;
    if !citation.ends_with(&url) || !metadata_field("License:\t")?.contains("CC-BY-3.0") {
        return Err(format!("Unexpected attribution or terms in PANGAEA {id}."));
    }
    Ok((
        Value::object([
            ("citation", citation.into()),
            ("url", url.into()),
            ("sha256", sha256_hex(raw.as_bytes()).into()),
            (
                "metadata",
                metadata
                    .strip_prefix("/* DATA DESCRIPTION:\n")
                    .unwrap_or(metadata)
                    .into(),
            ),
            ("headers", row(headers)),
            ("rows", Value::Array(lines.map(row).collect())),
        ]),
        event,
    ))
}

pub(crate) fn install(destination: &Path) -> Result<Pack, String> {
    let mut points = PointFile::new();
    for ((core_id, cores), (pick_id, picks)) in SNAPSHOT {
        let (cores, event) = publisher_table(core_id, cores)?;
        let (picks, pick_event) = publisher_table(pick_id, picks)?;
        if event != pick_event {
            return Err("Core and boundary products describe different events.".into());
        }
        let mut event_fields = event.split(" * ");
        let name = event_fields.next().ok_or("Missing PANGAEA event name.")?;
        let mut fields = Vec::new();
        for entry in event_fields {
            let (key, value) = entry
                .split_once(": ")
                .ok_or("Malformed PANGAEA event metadata.")?;
            fields.push((key, Value::from(value)));
        }
        let fields = Value::object(fields);
        let latitude = printed_number(label(&fields, "LATITUDE")?, "LATITUDE")?;
        let longitude = printed_number(label(&fields, "LONGITUDE")?, "LONGITUDE")?;
        let id = name.split(' ').next().ok_or("Missing PANGAEA event ID.")?;
        points.push(
            latitude,
            longitude,
            &Value::object([
                ("label", id.into()),
                (
                    "original",
                    Value::object([
                        ("event_name", name.into()),
                        ("event", fields),
                        ("cores", cores),
                        ("boundaries", picks),
                    ]),
                ),
            ]),
        );
    }
    let layer = Value::object([
        ("id", LAYER_ID.into()),
        ("title", "New Jersey shelf borehole logs".into()),
        ("kind", "points".into()),
        ("file", "boreholes.mlv".into()),
        ("record_schema", SCHEMA.into()),
        ("source", "Expedition 313 Scientists (2010) · PANGAEA".into()),
        ("source_url", PORTAL.into()),
        ("source_product", "IODP Expedition 313, six DOI-identified core and seismic boundary tables".into()),
        ("source_crs", "Publisher latitude and east longitude; horizontal datum unreported in the TSV".into()),
        ("license", LICENSE.into()),
        ("coverage", "New Jersey shallow shelf · three IODP Expedition 313 boreholes".into()),
        ("scale", "612 core runs · 87 seismic boundary records".into()),
        ("description", "Core measurements and publisher interpretations at individual boreholes. Depth is below each local seafloor.".into()),
        ("default_enabled", Value::Bool(true)),
    ]);
    points.save(
        destination,
        PACK_ID,
        "IODP 313 · New Jersey shallow shelf",
        layer,
    )
}

fn printed_number(text: &str, field: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("{field} needs a finite decimal value."))
}

#[derive(Clone)]
pub(crate) struct CoreRun {
    pub(crate) top_m: f64,
    pub(crate) bottom_m: f64,
    pub(crate) recovery_pct: f64,
    drilled_m: f64,
    recovered_m: f64,
    offset_m: f64,
}

impl CoreRun {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn at(&self, depth_m: f64) -> bool {
        self.top_m <= depth_m
            && (depth_m < self.bottom_m || self.top_m == self.bottom_m && depth_m == self.top_m)
    }

    fn value(&self) -> Value {
        Value::object([
            ("top_m", self.top_m.into()),
            ("bottom_m", self.bottom_m.into()),
            ("drilled_m", self.drilled_m.into()),
            ("recovered_m", self.recovered_m.into()),
            ("recovery_pct", self.recovery_pct.into()),
            ("cumulative_offset_m", self.offset_m.into()),
        ])
    }
}

#[derive(Clone)]
pub(crate) struct Boundary {
    pub(crate) label: String,
    pub(crate) depth_m: Option<f64>,
    pub(crate) depth_text: String,
}

// Qualified values, alternate picks, ranges, and other depth datums remain original text.
fn single_pick(text: &str) -> Option<f64> {
    let (whole, fraction) = text
        .split_once('.')
        .map_or((text, None), |(a, b)| (a, Some(b)));
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && fraction.is_none_or(digits))
        .then(|| printed_number(text, "seismic pick").ok())
        .flatten()
}

#[derive(Clone)]
enum Records {
    Iodp {
        event: Value,
        cores: Table,
        boundaries: Table,
    },
    Index(Value),
}

#[derive(Clone)]
pub(crate) struct Borehole {
    feature_id: u32,
    pub(crate) id: String,
    pub(crate) site: Coordinate,
    pub(crate) penetration_m: Option<f64>,
    records: Records,
    pub(crate) runs: Vec<CoreRun>,
    pub(crate) picks: Vec<Boundary>,
}

impl Borehole {
    fn read(feature_id: u32, site: Coordinate, properties: &Value) -> Result<Self, String> {
        let id = label(properties, "label")?.to_owned();
        let original = field(properties, "original")?;
        let event = field(original, "event")?;
        let name = label(original, "event_name")?;
        if name.split_whitespace().next() != Some(&id)
            || printed_number(label(event, "LATITUDE")?, "LATITUDE")? != site.lat
            || printed_number(label(event, "LONGITUDE")?, "LONGITUDE")? != site.lon
        {
            return Err(
                "Borehole geometry must match the published event coordinates and ID.".into(),
            );
        }
        let penetration_m = printed_number(
            label(event, "PENETRATION")?
                .strip_suffix(" m")
                .ok_or("Expected penetration in metres.")?,
            "PENETRATION",
        )?;
        if penetration_m <= 0.0 {
            return Err("Borehole penetration must be positive.".into());
        }
        let cores = Table::read(field(original, "cores")?)?;
        if cores.headers != CORE_FIELDS {
            return Err("Unexpected publisher core-summary fields.".into());
        }
        let mut identifiers = HashSet::new();
        let runs = cores
            .rows
            .iter()
            .map(|row| {
                let within_hole = row[0]
                    .strip_prefix(&id)
                    .is_some_and(|tail| tail.starts_with('-') && tail.len() > 1);
                if !within_hole || !identifiers.insert(&row[0]) {
                    return Err(format!("Invalid or repeated core ID {}.", row[0]));
                }
                let top_m = printed_number(&row[1], CORE_FIELDS[1])?;
                let drilled_m = printed_number(&row[2], CORE_FIELDS[2])?;
                let offset_m = printed_number(&row[3], CORE_FIELDS[3])?;
                let recovered_m = printed_number(&row[4], CORE_FIELDS[4])?;
                let recovery_pct = printed_number(&row[5], CORE_FIELDS[5])?;
                // Both input lengths are recorded to centimetres in this pinned product.
                let bottom_m = ((top_m + drilled_m) * 100.0).round() / 100.0;
                if top_m < 0.0
                    || drilled_m < 0.0
                    || recovered_m < 0.0
                    || recovery_pct < 0.0
                    || !bottom_m.is_finite()
                {
                    return Err(format!("Invalid depth or recovery in {}.", row[0]));
                }
                Ok(CoreRun {
                    top_m,
                    bottom_m,
                    recovery_pct,
                    drilled_m,
                    recovered_m,
                    offset_m,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let boundaries = Table::read(field(original, "boundaries")?)?;
        let depth = boundaries.column(PICKS_FIELD)?;
        let boundary = boundaries.column(BOUNDARY_FIELD)?;
        let picks = boundaries
            .rows
            .iter()
            .map(|row| Boundary {
                label: row[boundary].clone(),
                depth_m: single_pick(&row[depth]),
                depth_text: row[depth].clone(),
            })
            .collect();
        Ok(Self {
            feature_id,
            id,
            site,
            penetration_m: Some(penetration_m),
            records: Records::Iodp {
                event: event.clone(),
                cores,
                boundaries,
            },
            runs,
            picks,
        })
    }

    fn from_index(feature_id: u32, site: Coordinate, properties: &Value) -> Result<Self, String> {
        let record = field(properties, "original")?;
        let id = label(record, "borehole_id")?.to_owned();
        if label(record, "depth_reference")? != INDEX_DEPTH || label(properties, "code")? != id {
            return Err("Invalid borehole index reference or depth basis.".into());
        }
        let source = field(record, "source_feature")?;
        let coordinates = field(field(source, "geometry")?, "coordinates")?;
        if coordinates != &Value::Array(vec![site.lon.into(), site.lat.into()])
            || number(source, "id")? != f64::from(feature_id)
            || label(field(source, "properties")?, "reference")? != id
        {
            return Err("Index geometry and IDs must match the original record.".into());
        }
        let penetration_m = match field(record, "reported_length_m")? {
            Value::Null => None,
            Value::Number(depth) if depth.is_finite() && *depth > 0.0 => Some(*depth),
            _ => return Err("Index length must be a positive value in metres or null.".into()),
        };
        Ok(Self {
            feature_id,
            id,
            site,
            penetration_m,
            records: Records::Index(record.clone()),
            runs: Vec::new(),
            picks: Vec::new(),
        })
    }

    pub(crate) fn index_record(&self) -> Option<&Value> {
        match &self.records {
            Records::Index(record) => Some(record),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn run_details(&self, index: usize) -> String {
        match &self.records {
            Records::Iodp { cores, .. } => cores.describe(index),
            _ => String::new(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn pick_details(&self, index: usize) -> String {
        match &self.records {
            Records::Iodp { boundaries, .. } => boundaries.describe(index),
            _ => String::new(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn extent_m(&self) -> f64 {
        self.runs
            .iter()
            .map(|run| run.bottom_m)
            .chain(self.picks.iter().filter_map(|pick| pick.depth_m))
            .fold(self.penetration_m.unwrap_or(0.0), f64::max)
    }
}

pub(super) fn read(
    body: Body,
    dataset: &Dataset,
    schema: &str,
    response: Option<&Value>,
) -> Result<Vec<Borehole>, String> {
    let Dataset::Vector(vector) = dataset else {
        return Err("A borehole log layer needs point geometry.".into());
    };
    let max = if schema == INDEX_SCHEMA {
        response.ok_or("A borehole index layer requires the original publisher response.")?;
        250
    } else {
        64
    };
    if body != Body::Earth
        || vector.kind != Kind::Points
        || !(1..=max).contains(&vector.features.len())
    {
        return Err(format!(
            "Choose a layer with one to {max} Earth borehole points."
        ));
    }
    let mut ids = HashSet::new();
    let mut features = HashSet::new();
    vector
        .features
        .iter()
        .map(|feature| {
            let [part] = feature.parts.as_slice() else {
                return Err("A borehole needs exactly one point.".into());
            };
            let mut coordinates = vector.coordinates(part);
            let (lon, lat) = coordinates.next().ok_or("Missing borehole geometry.")?;
            if coordinates.next().is_some() {
                return Err("A borehole needs exactly one point.".into());
            }
            let properties = vector.properties(feature);
            let attributes = field(&properties, "attributes")?;
            let site = Coordinate { lat, lon };
            let borehole = if schema == INDEX_SCHEMA {
                Borehole::from_index(feature.id, site, attributes)
            } else {
                Borehole::read(feature.id, site, attributes)
            }
            .map_err(|error| format!("Borehole {}: {error}", feature.id))?;
            if (schema == SCHEMA && !ids.insert(borehole.id.clone()))
                || !features.insert(feature.id)
            {
                return Err("Duplicate borehole ID or feature ID.".into());
            }
            Ok(borehole)
        })
        .collect()
}

pub(crate) struct Column {
    pub(crate) hole: Borehole,
    pub(crate) distance_m: f64,
    pub(crate) cross_track_m: f64,
}

pub(crate) struct Section {
    pub(crate) columns: Vec<Column>,
    pub(crate) distance_m: f64,
    #[cfg(target_os = "macos")]
    pub(crate) title: String,
    #[cfg(target_os = "macos")]
    pub(crate) is_index: bool,
    start: Coordinate,
    end: Coordinate,
    max_offset_m: f64,
    source: Value,
    layer_sha256: String,
    manifest_sha256: String,
}

struct Projection {
    start: Vec3,
    along: Vec3,
    normal: Vec3,
    arc: f64,
}

impl Projection {
    fn new(start: Coordinate, end: Coordinate) -> Result<Self, String> {
        if !super::valid_coordinate(start.lat, start.lon)
            || !super::valid_coordinate(end.lat, end.lon)
        {
            return Err(
                "Use latitude ±90° and east longitude ±180° for the section endpoints.".into(),
            );
        }
        let start = Vec3::from_geo(start.lat, start.lon);
        let end = Vec3::from_geo(end.lat, end.lon);
        let normal = start.cross(end);
        let sine = normal.norm();
        if sine <= 1e-12 {
            return Err("Choose distinct section endpoints that are less than 180° apart.".into());
        }
        let normal = normal / sine;
        Ok(Self {
            start,
            along: normal.cross(start),
            normal,
            arc: sine.atan2(start.dot(end)),
        })
    }

    fn locate(&self, site: Coordinate, max_offset_m: f64) -> Option<(f64, f64)> {
        const EPSILON_M: f64 = 1e-6;
        let site = Vec3::from_geo(site.lat, site.lon);
        let distance = site.dot(self.along).atan2(site.dot(self.start)) * profile::EARTH_RADIUS_M;
        let length = self.arc * profile::EARTH_RADIUS_M;
        let offset = site.dot(self.normal).clamp(-1.0, 1.0).asin() * profile::EARTH_RADIUS_M;
        (distance >= -EPSILON_M
            && distance <= length + EPSILON_M
            && offset.abs() <= max_offset_m + EPSILON_M)
            .then(|| {
                (
                    if distance.abs() <= EPSILON_M {
                        0.0
                    } else if (distance - length).abs() <= EPSILON_M {
                        length
                    } else {
                        distance
                    },
                    if offset.abs() <= EPSILON_M {
                        0.0
                    } else {
                        offset
                    },
                )
            })
    }
}

impl Section {
    pub(crate) fn read(pack: &Pack, layer_id: &str, request: &Value) -> Result<Self, String> {
        let layer = pack.layer(layer_id)?;
        let start = Coordinate {
            lat: number(request, "start_latitude")?,
            lon: number(request, "start_longitude")?,
        };
        let end = Coordinate {
            lat: number(request, "end_latitude")?,
            lon: number(request, "end_longitude")?,
        };
        Self::sample(pack, layer, start, end, number(request, "max_offset_m")?)
    }

    pub(crate) fn sample(
        pack: &Pack,
        layer: &Layer,
        start: Coordinate,
        end: Coordinate,
        max_offset_m: f64,
    ) -> Result<Self, String> {
        let boreholes = layer.boreholes()?;
        if boreholes.is_empty() || pack.body != Body::Earth {
            return Err("Choose an Earth borehole log layer.".into());
        }
        if !(0.0..std::f64::consts::FRAC_PI_2 * profile::EARTH_RADIUS_M).contains(&max_offset_m) {
            return Err("Use a nonnegative cross-track limit shorter than one quarter of Earth's circumference.".into());
        }
        let projection = Projection::new(start, end)?;
        let mut columns = boreholes
            .iter()
            .filter_map(|hole| {
                projection
                    .locate(hole.site, max_offset_m)
                    .map(|(distance_m, cross_track_m)| Column {
                        hole: hole.clone(),
                        distance_m,
                        cross_track_m,
                    })
            })
            .collect::<Vec<_>>();
        columns.sort_by(|a, b| {
            a.distance_m
                .total_cmp(&b.distance_m)
                .then_with(|| a.hole.id.cmp(&b.hole.id))
        });
        let layer_sha256 = layer.digest()?.to_owned();
        let manifest_sha256 = pack.manifest_sha256().to_owned();
        let source = Value::object([
            ("pack_id", pack.id.as_str().into()),
            ("pack_version", pack.version.as_str().into()),
            ("layer", layer.metadata()?),
            ("manifest_sha256", manifest_sha256.as_str().into()),
            ("layer_sha256", layer_sha256.as_str().into()),
        ]);
        Ok(Self {
            columns,
            distance_m: projection.arc * profile::EARTH_RADIUS_M,
            #[cfg(target_os = "macos")]
            title: layer.title.clone(),
            #[cfg(target_os = "macos")]
            is_index: layer.record_schema.as_deref() == Some(INDEX_SCHEMA),
            start,
            end,
            max_offset_m,
            source,
            layer_sha256,
            manifest_sha256,
        })
    }

    pub(crate) fn report(&self) -> Value {
        let columns = self
            .columns
            .iter()
            .map(|column| {
                let hole = &column.hole;
                let mut fields = Vec::from([
                    ("feature_id", f64::from(hole.feature_id).into()),
                    ("borehole_id", hole.id.as_str().into()),
                    ("distance_m", column.distance_m.into()),
                    ("cross_track_m", column.cross_track_m.into()),
                    ("coordinate", coordinate(hole.site)),
                ]);
                let Records::Iodp {
                    event,
                    cores,
                    boundaries,
                } = &hole.records
                else {
                    fields.extend([
                        ("record_kind", "publisher_borehole_index".into()),
                        (
                            "index_record",
                            hole.index_record().expect("index record").clone(),
                        ),
                    ]);
                    return Value::object(fields);
                };
                fields.extend([
                    (
                        "penetration_m",
                        hole.penetration_m.map_or(Value::Null, Value::from),
                    ),
                    ("event", event.clone()),
                    ("core_depth_reference", CORE_DEPTH.into()),
                    ("core_source", cores.value.clone()),
                    (
                        "core_runs",
                        Value::Array(hole.runs.iter().map(CoreRun::value).collect()),
                    ),
                    ("boundary_depth_reference", PICK_DEPTH.into()),
                    ("boundary_source", boundaries.value.clone()),
                    (
                        "boundary_picks",
                        Value::Array(
                            hole.picks
                                .iter()
                                .map(|pick| {
                                    Value::object([
                                        ("label", pick.label.as_str().into()),
                                        ("reported_depth_text", pick.depth_text.as_str().into()),
                                        (
                                            "plotted_depth_m",
                                            pick.depth_m.map_or(Value::Null, Value::from),
                                        ),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]);
                Value::object(fields)
            })
            .collect();
        Value::object([
            ("format", SECTION_FORMAT.into()),
            ("algorithm", ALGORITHM.into()),
            ("earth_radius_m", profile::EARTH_RADIUS_M.into()),
            ("radius_source", profile::SPHERICAL_RADIUS_SOURCE.into()),
            ("start", coordinate(self.start)),
            ("end", coordinate(self.end)),
            ("max_offset_m", self.max_offset_m.into()),
            ("distance_m", self.distance_m.into()),
            ("source", self.source.clone()),
            ("columns", Value::Array(columns)),
        ])
    }

    pub(crate) fn csv(&self) -> String {
        let mut output = String::from(
            "algorithm,manifest_sha256,layer_sha256,borehole_id,feature_id,latitude_deg,longitude_east_deg,distance_m,cross_track_m,record_kind,source_data_row,depth_reference,top_m,bottom_m,recovered_m,recovery_pct,pick_depth_m,source_url,source_sha256,original_row_json\n",
        );
        for column in &self.columns {
            let hole = &column.hole;
            let prefix = format!(
                "{ALGORITHM},{},{},{},{},{},{},{},{}",
                self.manifest_sha256,
                self.layer_sha256,
                csv_text(&hole.id),
                hole.feature_id,
                hole.site.lat,
                hole.site.lon,
                column.distance_m,
                column.cross_track_m
            );
            let Records::Iodp {
                cores, boundaries, ..
            } = &hole.records
            else {
                let record = hole.index_record().expect("index record");
                let layer = self.source.get("layer").unwrap_or(&Value::Null);
                let digest = layer
                    .get("publisher_response")
                    .and_then(|value| value.get("sha256"))
                    .and_then(Value::text)
                    .unwrap_or("");
                let url = record
                    .get("source_log_url")
                    .and_then(Value::text)
                    .or_else(|| layer.get("source_url").and_then(Value::text))
                    .unwrap_or("");
                let length = hole
                    .penetration_m
                    .map_or_else(String::new, |m| m.to_string());
                let _ = writeln!(
                    output,
                    "{prefix},publisher_borehole_index,,{},,{length},,,,{},{},{}",
                    csv_text(INDEX_DEPTH),
                    csv_text(url),
                    digest,
                    csv_text(&record.encode())
                );
                continue;
            };
            let suffix = |table: &Table, row_index: usize| {
                csv_text(table.text("url"))
                    + ","
                    + table.text("sha256")
                    + ","
                    + &csv_text(&table.observation(row_index).encode())
            };
            for (index, core) in hole.runs.iter().enumerate() {
                let _ = writeln!(
                    output,
                    "{prefix},observed_core_run,{},{},{},{},{},{},,{}",
                    index + 1,
                    csv_text(CORE_DEPTH),
                    core.top_m,
                    core.bottom_m,
                    core.recovered_m,
                    core.recovery_pct,
                    suffix(cores, index)
                );
            }
            for (index, pick) in hole.picks.iter().enumerate() {
                let depth = pick.depth_m.map_or_else(String::new, |m| m.to_string());
                let _ = writeln!(
                    output,
                    "{prefix},interpreted_boundary,{},{},,,,,{depth},{}",
                    index + 1,
                    csv_text(PICK_DEPTH),
                    suffix(boundaries, index)
                );
            }
        }
        output
    }
}

fn coordinate(site: Coordinate) -> Value {
    Value::object([
        ("latitude", site.lat.into()),
        ("longitude_east", site.lon.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_respects_endpoints_dateline_and_swath() {
        let a = Coordinate {
            lat: 0.0,
            lon: 179.0,
        };
        let b = Coordinate {
            lat: 0.0,
            lon: -179.0,
        };
        let p = Projection::new(a, b).unwrap();
        let middle = Coordinate {
            lat: 0.05,
            lon: 180.0,
        };
        let (along, across) = p.locate(middle, 6000.0).unwrap();
        assert!((along - profile::EARTH_RADIUS_M * 1.0_f64.to_radians()).abs() < 1e-6);
        assert!((across + profile::EARTH_RADIUS_M * 0.05_f64.to_radians()).abs() < 1e-6);
        assert!(p.locate(middle, 5000.0).is_none());
        assert!(
            p.locate(
                Coordinate {
                    lat: 0.0,
                    lon: 178.9
                },
                6000.0
            )
            .is_none()
        );
        assert_eq!(p.locate(a, 0.0), Some((0.0, 0.0)));
        assert_eq!(
            p.locate(b, 0.0),
            Some((p.arc * profile::EARTH_RADIUS_M, 0.0))
        );
        let reversed = Projection::new(b, a)
            .unwrap()
            .locate(middle, 6000.0)
            .unwrap();
        assert!((reversed.0 - along).abs() < 1e-6 && (reversed.1 + across).abs() < 1e-6);
        assert!(Projection::new(a, a).is_err());
    }

    #[test]
    fn picks_require_a_single_unqualified_number() {
        assert_eq!(single_pick("625.83"), Some(625.83));
        for qualified in [
            "",
            "NR",
            "?193.17",
            "349.72-351.59",
            "236.1/236.6/236.3",
            "753.80 mcd/753.22 mbsf",
        ] {
            assert_eq!(single_pick(qualified), None);
        }
        assert!(
            CoreRun {
                top_m: 10.3,
                bottom_m: 13.26,
                recovery_pct: 29.1,
                drilled_m: 2.96,
                recovered_m: 0.86,
                offset_m: 0.0
            }
            .at(11.0)
        );
    }
}
