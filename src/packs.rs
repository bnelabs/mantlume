pub(crate) mod age_table;
pub(crate) mod catalog;
pub(crate) mod geochronology;
pub(crate) mod georoc;
pub(crate) mod literature;
pub(crate) mod plate_model;
mod plate_rotation;
pub(crate) mod plate_topology;
mod point_import;
pub(crate) mod profile;
pub(crate) mod public_data;
mod sha256;
pub(crate) mod subsurface;
pub(crate) use sha256::hex as sha256_hex;

use crate::data::Body;
use crate::json::{self, Value};
use crate::scalar_math::ScalarMath;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const VECTOR_MAGIC: &[u8; 8] = b"MTLV001\n";
const GRID_MAGIC: &[u8; 8] = b"MTLG001\n";
const CELL: f64 = 5.0;
const COLS: usize = 72;
const ROWS: usize = 36;
const MIB: u64 = 1024 * 1024;
const MAX_PACK_BYTES: u64 = 2 * 1024 * MIB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Areas,
    Lines,
    Points,
    Grid,
}

impl Kind {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "polygons" => Ok(Self::Areas),
            "lines" => Ok(Self::Lines),
            "points" => Ok(Self::Points),
            "grid" => Ok(Self::Grid),
            _ => Err(format!("Unsupported pack layer kind {name}.")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Areas => "polygons",
            Self::Lines => "lines",
            Self::Points => "points",
            Self::Grid => "grid",
        }
    }

    fn minimum_points(self) -> usize {
        match self {
            Self::Areas => 4,
            Self::Lines => 2,
            Self::Points => 1,
            Self::Grid => 0,
        }
    }
}

pub struct Pack {
    pub id: String,
    pub title: String,
    pub version: String,
    pub body: Body,
    pub path: PathBuf,
    pub layers: Vec<Layer>,
    pub(crate) plate_model: Option<plate_model::Model>,
    manifest_sha256: String,
    content_pin: OnceLock<Value>,
}

pub struct Layer {
    pub id: String,
    pub title: String,
    pub source: String,
    pub source_url: String,
    pub source_product: Option<String>,
    pub source_crs: String,
    pub license: String,
    pub coverage: String,
    pub scale: String,
    pub description: String,
    pub record_schema: Option<String>,
    publisher_response: Option<Value>,
    pub default_enabled: bool,
    pub dataset: Dataset,
    pub(crate) dated_samples: Vec<geochronology::DatedSample>,
    pub(crate) boreholes: Vec<subsurface::Borehole>,
}

pub enum Dataset {
    Vector(Vector),
    Grid(Grid),
}

pub struct Vector {
    bytes: Vec<u8>,
    pub features: Vec<Feature>,
    pub kind: Kind,
    index: Vec<Vec<u32>>,
    vertices: usize,
}

pub struct Feature {
    pub id: u32,
    pub color: [u8; 3],
    pub extent: Extent,
    attributes: Range<usize>,
    pub parts: Vec<Part>,
}

pub struct Part {
    pub group: u32,
    pub extent: Extent,
    pub count: usize,
    start: usize,
}

#[derive(Clone, Copy)]
pub struct Extent {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl Extent {
    pub const WORLD: Self = Self {
        west: -180.,
        south: -90.,
        east: 180.,
        north: 90.,
    };
    fn empty() -> Self {
        Self {
            west: 180.,
            south: 90.,
            east: -180.,
            north: -90.,
        }
    }
    fn add(&mut self, lon: f64, lat: f64) {
        self.west = self.west.min(lon);
        self.east = self.east.max(lon);
        self.south = self.south.min(lat);
        self.north = self.north.max(lat);
    }
    fn extend(&mut self, other: Self) {
        self.add(other.west, other.south);
        self.add(other.east, other.north);
    }
    fn contains(self, lon: f64, lat: f64) -> bool {
        self.west <= lon && lon <= self.east && self.south <= lat && lat <= self.north
    }
    pub fn intersects(self, other: Self) -> bool {
        self.west <= other.east
            && self.east >= other.west
            && self.south <= other.north
            && self.north >= other.south
    }
    fn indices(self) -> impl Iterator<Item = usize> {
        let xs = column(self.west)..=column(self.east);
        let ys = row(self.south)..=row(self.north);
        ys.flat_map(move |y| xs.clone().map(move |x| y * COLS + x))
    }
}

fn column(lon: f64) -> usize {
    (((lon + 180.) / CELL).floor() as usize).min(COLS - 1)
}
fn row(lat: f64) -> usize {
    (((lat + 90.) / CELL).floor() as usize).min(ROWS - 1)
}

pub struct Grid {
    bytes: Vec<u8>,
    bounds: Option<Extent>,
    pub width: usize,
    pub height: usize,
    pub units: String,
    pub datum: String,
    pub quantity: Option<String>,
    pub scale: f64,
    pub offset: f64,
    pub display_low: f64,
    pub display_high: f64,
}

pub(crate) struct GridCell {
    pub(crate) column: usize,
    pub(crate) row: usize,
    pub(crate) value: Option<f64>,
}

fn required<'a>(entry: &'a Value, key: &str) -> Result<&'a str, String> {
    entry
        .get(key)
        .and_then(Value::text)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("The pack manifest needs {key}."))
}

fn id(entry: &Value, key: &str) -> Result<String, String> {
    let id = required(entry, key)?;
    if id.len() > 80
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(format!("Invalid {key} in the pack manifest."));
    }
    Ok(id.into())
}

fn read_at_most(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} must be a regular file.", path.display()));
    }
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if length > max {
        return Err(format!(
            "{} exceeds the supported pack file size.",
            path.display()
        ));
    }
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != length {
        return Err(format!(
            "{} changed while reading the pack.",
            path.display()
        ));
    }
    Ok(bytes)
}

impl Pack {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = if path.is_dir() {
            path.join("manifest.json")
        } else {
            path.to_path_buf()
        };
        let manifest = fs::canonicalize(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let folder = manifest
            .parent()
            .ok_or("A pack manifest needs a directory.")?;
        let bytes = read_at_most(&manifest, 1024 * 1024)?;
        let content = std::str::from_utf8(&bytes).map_err(|_| "Pack manifests use UTF-8 JSON.")?;
        let document = json::parse(content)?;
        if required(&document, "format")? != "mantlume-atlas/1" {
            return Err("This version of Palikoi accepts mantlume-atlas/1 packs.".into());
        }
        let id = id(&document, "id")?;
        let title = required(&document, "title")?.to_owned();
        let version = required(&document, "version")?.to_owned();
        let body_name = required(&document, "body")?;
        let body = Body::ALL
            .into_iter()
            .find(|b| b.name().eq_ignore_ascii_case(body_name))
            .ok_or_else(|| format!("Unsupported pack body {body_name}."))?;
        if required(&document, "coordinates")? != "geographic-east-positive" {
            return Err("Pack coordinates must use east-positive degrees.".into());
        }
        let Some(Value::Array(entries)) = document.get("layers") else {
            return Err("The manifest needs a layer list.".into());
        };
        if entries.len() > 48 || (entries.is_empty() && document.get("plate_model").is_none()) {
            return Err("A pack needs 1–48 layers.".into());
        }
        let plate_model = document
            .get("plate_model")
            .map(|entry| {
                if body != Body::Earth {
                    return Err("This plate model format is specific to Earth.".into());
                }
                plate_model::Model::read(entry, folder)
            })
            .transpose()?;
        let mut layers = Vec::with_capacity(entries.len());
        let mut ids = HashSet::new();
        let mut total_bytes = 0;
        for entry in entries {
            let layer = Layer::read(entry, folder, &mut total_bytes, body)?;
            if !ids.insert(layer.id.clone()) {
                return Err(format!("Repeated layer ID {}.", layer.id));
            }
            layers.push(layer);
        }
        Ok(Self {
            id,
            title,
            version,
            body,
            path: manifest,
            layers,
            plate_model,
            manifest_sha256: sha256::hex(&bytes),
            content_pin: OnceLock::new(),
        })
    }

    pub(crate) fn content_pin(&self) -> &Value {
        self.content_pin.get_or_init(|| {
            Value::object([
                ("body", self.body.name().into()),
                ("id", self.id.as_str().into()),
                ("version", self.version.as_str().into()),
                ("manifest_sha256", self.manifest_sha256.as_str().into()),
                (
                    "layers",
                    Value::object(self.layers.iter().map(|layer| {
                        let bytes = match &layer.dataset {
                            Dataset::Vector(data) => &data.bytes,
                            Dataset::Grid(data) => &data.bytes,
                        };
                        (layer.id.as_str(), sha256::hex(bytes).into())
                    })),
                ),
            ])
        })
    }

    pub fn metadata(&self) -> Value {
        let mut fields = vec![
            ("id", self.id.as_str().into()),
            ("title", self.title.as_str().into()),
            ("version", self.version.as_str().into()),
            ("body", self.body.name().into()),
            (
                "layers",
                Value::Array(self.layers.iter().map(Layer::metadata).collect()),
            ),
        ];
        if let Some(model) = &self.plate_model {
            fields.push(("plate_model", model.metadata().clone()));
        }
        Value::object(fields)
    }

    pub(crate) fn verify(&self) -> Result<Value, String> {
        if let Some(model) = &self.plate_model {
            model.verify()?;
        }
        Ok(self.metadata())
    }

    pub(crate) fn reconstruction_model(&self) -> Result<&plate_model::Model, String> {
        self.plate_model
            .as_ref()
            .ok_or_else(|| format!("Pack {} has no Earth plate reconstruction model.", self.id))
    }

    pub fn inspect(&self, lat: f64, lon: f64) -> Value {
        let exact = self
            .layers
            .iter()
            .filter_map(|layer| layer.at(lat, lon))
            .collect();
        Value::object([
            ("pack", self.id.as_str().into()),
            ("version", self.version.as_str().into()),
            ("body", self.body.name().into()),
            ("latitude", lat.into()),
            ("longitude", lon.into()),
            ("layers", Value::Array(exact)),
        ])
    }

    pub fn feature(&self, layer_id: &str, feature_id: u32) -> Result<Value, String> {
        let layer = self
            .layers
            .iter()
            .find(|layer| layer.id == layer_id)
            .ok_or_else(|| format!("No layer named {layer_id} in this pack."))?;
        let Dataset::Vector(vector) = &layer.dataset else {
            return Err("Grid layers use coordinate lookup.".into());
        };
        let feature = vector
            .features
            .iter()
            .find(|feature| feature.id == feature_id)
            .ok_or_else(|| format!("Source feature {feature_id} was not found in {layer_id}."))?;
        Ok(vector.properties(feature))
    }
}

impl Layer {
    fn read(
        entry: &Value,
        folder: &Path,
        total_bytes: &mut u64,
        body: Body,
    ) -> Result<Self, String> {
        let id = id(entry, "id")?;
        let relative = Path::new(required(entry, "file")?);
        let name = relative
            .file_name()
            .ok_or("Layer file names must be relative to the manifest.")?;
        if relative.as_os_str() != name {
            return Err("Place each layer file beside the manifest.".into());
        }
        let file =
            fs::canonicalize(folder.join(relative)).map_err(|e| format!("Layer {id}: {e}"))?;
        if file.parent() != Some(folder) {
            return Err("Keep layer files inside the pack folder.".into());
        }
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        *total_bytes = total_bytes.checked_add(size).ok_or("Pack size overflow.")?;
        if *total_bytes > MAX_PACK_BYTES {
            return Err("Split the data into packs totaling at most 2 GiB per manifest.".into());
        }
        let kind = Kind::parse(required(entry, "kind")?)?;
        let record_schema = entry
            .get("record_schema")
            .map(|_| required(entry, "record_schema").map(str::to_owned))
            .transpose()?;
        let publisher_response = entry
            .get("publisher_response")
            .map(|response| public_data::verify_raw_response(folder, response, total_bytes))
            .transpose()?;
        let bytes = read_at_most(&file, 960 * MIB)?;
        let dataset = if kind == Kind::Grid {
            Grid::read(bytes, entry).map(Dataset::Grid)
        } else {
            Vector::read(bytes, kind).map(Dataset::Vector)
        }
        .map_err(|error| format!("Layer {id}: {error}"))?;
        let dated_samples =
            if let Some(schema @ (geochronology::FORMAT | geochronology::EXCHANGE_FORMAT)) =
                record_schema.as_deref()
            {
                geochronology::read(body, &dataset, schema)
                    .map_err(|error| format!("Layer {id}: {error}"))?
            } else {
                Vec::new()
            };
        let boreholes = match record_schema.as_deref() {
            Some(schema @ (subsurface::SCHEMA | subsurface::INDEX_SCHEMA)) => {
                subsurface::read(body, &dataset, schema, publisher_response.as_ref())
                    .map_err(|error| format!("Layer {id}: {error}"))?
            }
            _ => Vec::new(),
        };
        Ok(Self {
            id,
            dataset,
            title: required(entry, "title")?.into(),
            source: required(entry, "source")?.into(),
            source_url: required(entry, "source_url")?.into(),
            source_product: entry
                .get("source_product")
                .map(|_| required(entry, "source_product").map(str::to_owned))
                .transpose()?,
            source_crs: required(entry, "source_crs")?.into(),
            license: required(entry, "license")?.into(),
            coverage: required(entry, "coverage")?.into(),
            scale: required(entry, "scale")?.into(),
            description: required(entry, "description")?.into(),
            record_schema,
            publisher_response,
            default_enabled: matches!(entry.get("default_enabled"), Some(Value::Bool(true))),
            dated_samples,
            boreholes,
        })
    }

    pub fn metadata(&self) -> Value {
        let (kind, stats) = match &self.dataset {
            Dataset::Vector(data) => (
                data.kind,
                Value::object([
                    ("features", (data.features.len() as f64).into()),
                    (
                        "with_geometry",
                        (data
                            .features
                            .iter()
                            .filter(|feature| !feature.parts.is_empty())
                            .count() as f64)
                            .into(),
                    ),
                    ("vertices", (data.vertices as f64).into()),
                ]),
            ),
            Dataset::Grid(data) => {
                let mut stats = std::collections::BTreeMap::from(
                    [
                        ("width", (data.width as f64).into()),
                        ("height", (data.height as f64).into()),
                        ("units", data.units.as_str().into()),
                        ("datum", data.datum.as_str().into()),
                        (
                            "quantity",
                            data.quantity.as_deref().map_or(Value::Null, Value::from),
                        ),
                    ]
                    .map(|(key, value)| (key.to_owned(), value)),
                );
                if let Some(bounds) = data.bounds {
                    stats.insert(
                        "bounds_east_degrees".into(),
                        Value::Array(
                            [bounds.west, bounds.south, bounds.east, bounds.north]
                                .into_iter()
                                .map(Value::Number)
                                .collect(),
                        ),
                    );
                }
                (Kind::Grid, Value::Object(stats))
            }
        };
        let mut fields = std::collections::BTreeMap::from(
            [
                ("id", self.id.as_str().into()),
                ("title", self.title.as_str().into()),
                ("kind", kind.name().into()),
                ("source", self.source.as_str().into()),
                ("source_url", self.source_url.as_str().into()),
                ("source_crs", self.source_crs.as_str().into()),
                ("license", self.license.as_str().into()),
                ("coverage", self.coverage.as_str().into()),
                ("scale", self.scale.as_str().into()),
                ("description", self.description.as_str().into()),
                ("stats", stats),
            ]
            .map(|(key, value)| (key.to_owned(), value)),
        );
        if let Some(schema) = &self.record_schema {
            fields.insert("record_schema".into(), schema.as_str().into());
        }
        if let Some(response) = &self.publisher_response {
            fields.insert("publisher_response".into(), response.clone());
        }
        if !self.dated_samples.is_empty() {
            fields.insert(
                "dated_samples".into(),
                (self.dated_samples.len() as f64).into(),
            );
        }
        if let Some(product) = &self.source_product {
            fields.insert("source_product".into(), product.as_str().into());
        }
        Value::Object(fields)
    }

    pub fn at(&self, lat: f64, lon: f64) -> Option<Value> {
        self.at_with_math(lat, lon, ScalarMath::Legacy)
    }

    pub(crate) fn at_with_math(&self, lat: f64, lon: f64, math: ScalarMath) -> Option<Value> {
        let values = match &self.dataset {
            Dataset::Vector(layer) if layer.kind == Kind::Areas => Value::Array(
                layer
                    .containing(lat, lon)
                    .take(64)
                    .map(|feature| layer.properties(feature))
                    .collect(),
            ),
            Dataset::Vector(layer) => {
                layer
                    .nearest(lat, lon, 0.08, math)
                    .map_or(Value::Null, |(feature, distance)| {
                        Value::object([
                            ("match", layer.properties(feature)),
                            ("approximate_distance_degrees", distance.into()),
                        ])
                    })
            }
            Dataset::Grid(layer) => Value::object([
                (
                    "value",
                    layer.sample(lat, lon).map_or(Value::Null, Value::Number),
                ),
                ("units", layer.units.as_str().into()),
                ("datum", layer.datum.as_str().into()),
            ]),
        };
        Some(Value::object([
            ("id", self.id.as_str().into()),
            ("title", self.title.as_str().into()),
            ("source", self.source.as_str().into()),
            ("source_url", self.source_url.as_str().into()),
            ("scale", self.scale.as_str().into()),
            ("data", values),
        ]))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or("Layer byte count exceeds the address range.")?;
        let value = self
            .bytes
            .get(self.pos..end)
            .ok_or("Truncated pack layer.")?;
        self.pos = end;
        Ok(value)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
}

fn position(bytes: &[u8]) -> (f64, f64) {
    let longitude = f64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let latitude = f64::from_le_bytes(bytes[8..16].try_into().unwrap());
    (longitude, latitude)
}

impl Vector {
    fn read(bytes: Vec<u8>, kind: Kind) -> Result<Self, String> {
        let mut scan = Reader {
            bytes: &bytes,
            pos: 0,
        };
        if scan.take(8)? != VECTOR_MAGIC {
            return Err("Unrecognized vector layer format.".into());
        }
        let n = scan.u32()? as usize;
        if n > bytes.len() / 18 || n > 3_500_000 {
            return Err("Invalid vector feature count.".into());
        }
        let mut features = Vec::with_capacity(n);
        let mut vertices = 0;
        for _ in 0..n {
            let id = scan.u32()?;
            let rgb = scan.take(4)?;
            let color = [rgb[0], rgb[1], rgb[2]];
            let length = scan.u32()? as usize;
            let part_count = scan.u32()? as usize;
            if length > 262_144 || part_count > scan.bytes.len() / 24 {
                return Err("Invalid vector record size.".into());
            }
            let start = scan.pos;
            let props = scan.take(length)?;
            if std::str::from_utf8(props).is_err()
                || props.first() != Some(&b'{')
                || props.last() != Some(&b'}')
            {
                return Err("Feature attributes require a UTF-8 JSON object.".into());
            }
            let attributes = start..scan.pos;
            let mut parts = Vec::with_capacity(part_count);
            let mut extent = Extent::empty();
            for _ in 0..part_count {
                let group = scan.u32()?;
                let count = scan.u32()? as usize;
                if count < kind.minimum_points() {
                    return Err("Invalid vector part length.".into());
                }
                if parts.last().is_some_and(|p: &Part| p.group > group) {
                    return Err("Vector part groups must be contiguous and ordered.".into());
                }
                let start = scan.pos;
                let coords = scan.take(
                    count
                        .checked_mul(16)
                        .ok_or("Vector coordinate count overflow.")?,
                )?;
                let mut bounds = Extent::empty();
                for pair in coords.as_chunks::<16>().0 {
                    let (longitude, latitude) = position(pair);
                    if !valid_coordinate(latitude, longitude) {
                        return Err(format!("Invalid geographic position in feature {id}."));
                    }
                    bounds.add(longitude, latitude);
                }
                if kind == Kind::Areas && coords[..16] != coords[coords.len() - 16..] {
                    return Err(format!("Unclosed polygon ring in feature {id}."));
                }
                vertices += count;
                extent.extend(bounds);
                parts.push(Part {
                    group,
                    extent: bounds,
                    count,
                    start,
                });
            }
            features.push(Feature {
                id,
                color,
                extent,
                attributes,
                parts,
            });
        }
        if scan.pos != bytes.len() {
            return Err("Unexpected trailing vector layer data.".into());
        }
        let mut index = vec![Vec::new(); COLS * ROWS];
        for (i, feature) in features.iter().enumerate() {
            if feature.parts.is_empty() {
                continue;
            }
            for cell in feature.extent.indices() {
                index[cell].push(i as u32);
            }
        }
        Ok(Self {
            bytes,
            features,
            kind,
            index,
            vertices,
        })
    }

    pub fn coordinates(&self, part: &Part) -> impl ExactSizeIterator<Item = (f64, f64)> + '_ {
        self.bytes[part.start..part.start + part.count * 16]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|b| position(b))
    }

    pub fn properties(&self, feature: &Feature) -> Value {
        let text =
            std::str::from_utf8(&self.bytes[feature.attributes.clone()]).expect("validated UTF-8");
        Value::object([
            ("feature_id", f64::from(feature.id).into()),
            ("has_geometry", Value::Bool(!feature.parts.is_empty())),
            ("attributes", json::parse(text).unwrap_or(Value::Null)),
        ])
    }

    pub fn visible(&self, views: &[Extent]) -> Vec<&Feature> {
        if views.len() == 1
            && views[0].west == -180.
            && views[0].east == 180.
            && views[0].south == -90.
            && views[0].north == 90.
        {
            return self.features.iter().collect();
        }
        let mut seen = HashSet::new();
        let mut selected = Vec::new();
        for view in views {
            for cell in view.indices() {
                for &i in &self.index[cell] {
                    let feature = &self.features[i as usize];
                    if seen.insert(i) && views.iter().any(|v| feature.extent.intersects(*v)) {
                        selected.push((i, feature));
                    }
                }
            }
        }
        selected.sort_unstable_by_key(|(i, _)| *i);
        selected.into_iter().map(|(_, feature)| feature).collect()
    }

    pub(crate) fn containing(&self, lat: f64, lon: f64) -> impl Iterator<Item = &Feature> {
        let cell = row(lat) * COLS + column(lon);
        self.index[cell]
            .iter()
            .map(|&i| &self.features[i as usize])
            .filter(move |feature| {
                if !feature.extent.contains(lon, lat) {
                    return false;
                }
                feature
                    .parts
                    .chunk_by(|a, b| a.group == b.group)
                    .any(|polygon| {
                        let mut inside = false;
                        for part in polygon {
                            if !part.extent.contains(lon, lat) {
                                continue;
                            }
                            match ring_at(self.coordinates(part), lon, lat) {
                                Location::OnEdge => return true,
                                Location::Inside => inside = !inside,
                                Location::Outside => {}
                            }
                        }
                        inside
                    })
            })
    }

    pub(crate) fn nearest(
        &self,
        lat: f64,
        lon: f64,
        within: f64,
        math: ScalarMath,
    ) -> Option<(&Feature, f64)> {
        let stretch = math.latitude_cos(lat).max(0.001);
        let span = within / stretch;
        let north = (lat + within).min(90.);
        let south = (lat - within).max(-90.);
        let mut views = vec![Extent {
            west: (lon - span).max(-180.),
            east: (lon + span).min(180.),
            south,
            north,
        }];
        if lon - span < -180. {
            views.push(Extent {
                west: (lon - span + 360.).max(-180.),
                east: 180.,
                south,
                north,
            });
        }
        if lon + span > 180. {
            views.push(Extent {
                west: -180.,
                east: (lon + span - 360.).min(180.),
                south,
                north,
            });
        }
        let mut best = None::<(&Feature, f64)>;
        let local = |(x, y): (f64, f64)| {
            (
                ((x - lon + 180.).rem_euclid(360.) - 180.) * stretch,
                y - lat,
            )
        };
        for feature in self.visible(&views) {
            for part in feature
                .parts
                .iter()
                .filter(|p| views.iter().any(|v| p.extent.intersects(*v)))
            {
                let mut points = self.coordinates(part).map(local);
                let Some(mut previous) = points.next() else {
                    continue;
                };
                let mut distance = math.planar_length(previous.0, previous.1);
                for current in points {
                    let d = (current.0 - previous.0, current.1 - previous.1);
                    let length = d.0 * d.0 + d.1 * d.1;
                    if length > 0. && self.kind == Kind::Lines {
                        let t = (-(previous.0 * d.0 + previous.1 * d.1) / length).clamp(0., 1.);
                        distance = distance
                            .min(math.planar_length(previous.0 + t * d.0, previous.1 + t * d.1));
                    } else {
                        distance = distance.min(math.planar_length(current.0, current.1));
                    }
                    previous = current;
                }
                if distance <= within && best.is_none_or(|(_, old)| distance < old) {
                    best = Some((feature, distance));
                }
            }
        }
        best
    }
}

#[derive(PartialEq, Eq)]
enum Location {
    Outside,
    Inside,
    OnEdge,
}

fn ring_at(mut vertices: impl Iterator<Item = (f64, f64)>, x: f64, y: f64) -> Location {
    let Some(mut a) = vertices.next() else {
        return Location::Outside;
    };
    let mut inside = false;
    for b in vertices {
        if ((x - a.0) * (b.1 - a.1) - (y - a.1) * (b.0 - a.0)).abs() <= 1.0e-12
            && a.0.min(b.0) <= x
            && x <= a.0.max(b.0)
            && a.1.min(b.1) <= y
            && y <= a.1.max(b.1)
        {
            return Location::OnEdge;
        }
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        a = b;
    }
    if inside {
        Location::Inside
    } else {
        Location::Outside
    }
}

impl Grid {
    #[cfg(target_os = "macos")]
    pub fn regional(&self) -> bool {
        self.bounds.is_some()
    }

    fn read(bytes: Vec<u8>, entry: &Value) -> Result<Self, String> {
        let mut reader = Reader {
            bytes: &bytes,
            pos: 0,
        };
        if reader.take(8)? != GRID_MAGIC {
            return Err("Unrecognized grid layer format.".into());
        }
        let width = reader.u32()? as usize;
        let height = reader.u32()? as usize;
        let bounds = entry.get("bounds_east_degrees").map(|value| {
            let invalid = "Grid bounds need [west, south, east, north] in east-positive degrees, without crossing the longitude seam.";
            let Value::Array(values) = value else { return Err(invalid); };
            let [west, south, east, north] = values.as_slice() else { return Err(invalid); };
            let [Some(west), Some(south), Some(east), Some(north)] =
                [west, south, east, north].map(Value::number) else {
                return Err(invalid);
            };
            if !valid_coordinate(south, west) || !valid_coordinate(north, east)
                || west >= east || south >= north {
                return Err(invalid);
            }
            Ok(Extent { west, south, east, north })
        }).transpose()?;
        if !(2..=100_000).contains(&height)
            || !(2..=100_000).contains(&width)
            || (bounds.is_none() && width != height.saturating_mul(2))
            || width
                .checked_mul(height)
                .and_then(|p| p.checked_mul(2))
                .and_then(|s| s.checked_add(16))
                != Some(bytes.len())
        {
            return Err("Invalid grid dimensions or byte count.".into());
        }
        let number = |key, default: f64| {
            entry
                .get(key)
                .and_then(Value::number)
                .filter(|n| n.is_finite())
                .unwrap_or(default)
        };
        let scale = number("sample_scale", 1.);
        let offset = number("sample_offset", 0.);
        let display_low = number("display_low", -6000.);
        let display_high = number("display_high", 8000.);
        if scale <= 0. || display_low >= display_high {
            return Err("Invalid grid sample scaling or display interval.".into());
        }
        Ok(Self {
            bytes,
            bounds,
            width,
            height,
            scale,
            offset,
            display_low,
            display_high,
            units: required(entry, "units")?.into(),
            datum: required(entry, "datum")?.into(),
            quantity: entry
                .get("quantity")
                .and_then(Value::text)
                .map(str::to_owned),
        })
    }

    pub fn sample(&self, lat: f64, lon: f64) -> Option<f64> {
        self.cell(lat, lon)?.value
    }

    pub(crate) fn cell(&self, lat: f64, lon: f64) -> Option<GridCell> {
        let (x_fraction, y_fraction) = if let Some(bounds) = self.bounds {
            if !bounds.contains(lon, lat) {
                return None;
            }
            (
                (lon - bounds.west) / (bounds.east - bounds.west),
                (bounds.north - lat) / (bounds.north - bounds.south),
            )
        } else {
            ((lon + 180.).rem_euclid(360.) / 360., (90. - lat) / 180.)
        };
        let x = ((x_fraction * self.width as f64) as usize).min(self.width - 1);
        let y = ((y_fraction * self.height as f64) as usize).min(self.height - 1);
        let start = 16 + 2 * (y * self.width + x);
        let value = i16::from_le_bytes(self.bytes[start..start + 2].try_into().unwrap());
        Some(GridCell {
            column: x,
            row: y,
            value: (value != i16::MIN).then_some(f64::from(value) * self.scale + self.offset),
        })
    }
}

pub fn valid_coordinate(lat: f64, lon: f64) -> bool {
    (-90. ..=90.).contains(&lat) && (-180. ..=180.).contains(&lon)
}

pub fn configured_manifests() -> Result<Vec<PathBuf>, String> {
    if let Some(paths) = configured_pack_paths() {
        return Ok(std::env::split_paths(&paths)
            .filter(|path| !path.as_os_str().is_empty())
            .collect());
    }
    let saved = [settings_file(false), settings_file(true)];
    let Some(path) = saved.into_iter().flatten().find(|path| path.exists()) else {
        return Ok(Vec::new());
    };
    let bytes = read_at_most(&path, 1024 * 1024)?;
    let content = std::str::from_utf8(&bytes).map_err(|_| "Atlas settings use UTF-8 JSON.")?;
    let Value::Array(paths) = json::parse(content)? else {
        return Err("Atlas settings must contain a path list.".into());
    };
    paths
        .iter()
        .map(|value| {
            value
                .text()
                .map(PathBuf::from)
                .ok_or("Invalid saved atlas path.".into())
        })
        .collect()
}

fn configured_pack_paths() -> Option<std::ffi::OsString> {
    std::env::var_os("PALIKOI_ATLAS_PACKS").or_else(|| std::env::var_os("MANTLUME_ATLAS_PACKS"))
}

fn settings_file(legacy: bool) -> Option<PathBuf> {
    Some(configuration_directory(legacy)?.join("atlas-packs.json"))
}

pub(crate) fn configuration_directory(legacy: bool) -> Option<PathBuf> {
    let directory = if legacy { "Mantlume" } else { "Palikoi" };
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(target_os = "windows")]
    let base = if legacy {
        if let Some(home) = std::env::var_os("HOME") {
            return Some(PathBuf::from(home).join(".config/mantlume"));
        }
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = (if legacy {
        None
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|path| Path::new(path).is_absolute())
            .map(PathBuf::from)
    })
    .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let directory = directory.to_ascii_lowercase();
    Some(base.join(directory))
}

#[cfg(target_os = "macos")]
pub fn save_manifests(paths: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    if configured_pack_paths().is_some() {
        return Ok(());
    }
    let file = settings_file(false).ok_or("Unable to locate atlas settings.")?;
    let directory = file.parent().expect("settings have a directory");
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let target = directory.join(format!(".atlas-packs-{}", std::process::id()));
    let data = Value::Array(
        paths
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned().into())
            .collect(),
    )
    .encode();
    let result = fs::write(&target, data).and_then(|()| fs::rename(&target, file));
    if result.is_err() {
        let _ = fs::remove_file(&target);
    }
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_grid_keeps_its_footprint_pixel_order_and_nodata() {
        let entry = json::parse(r#"{"bounds_east_degrees":[3,25,4,27],"sample_scale":0.5,"sample_offset":-2000,"units":"m","datum":"lunar sphere"}"#).unwrap();
        let mut bytes = GRID_MAGIC.to_vec();
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend(2_u32.to_le_bytes());
        for value in [0_i16, 2, i16::MIN, 6] {
            bytes.extend(value.to_le_bytes());
        }
        let grid = Grid::read(bytes, &entry).unwrap();
        assert_eq!(grid.sample(26.5, 3.25), Some(-2000.));
        assert_eq!(grid.sample(26.5, 3.75), Some(-1999.));
        assert_eq!(grid.sample(25.5, 3.25), None);
        assert_eq!(grid.sample(25., 4.), Some(-1997.));
        assert_eq!(grid.sample(26., 4.00001), None);
    }

    #[test]
    fn multipart_polygon_preserves_holes_and_matches_edge() {
        let square = |offset: f64, span: f64| {
            [
                (offset, offset),
                (offset + span, offset),
                (offset + span, offset + span),
                (offset, offset + span),
                (offset, offset),
            ]
        };
        let rings = [square(0., 12.), square(2., 2.), square(20., 5.)];
        let props = b"{\"label\":\"source formation\"}";
        let mut bytes = VECTOR_MAGIC.to_vec();
        for n in [1_u32, 42, 0, props.len() as u32, 3] {
            bytes.extend(n.to_le_bytes());
        }
        bytes.extend(props);
        for (g, ring) in [0_u32, 0, 1].into_iter().zip(rings) {
            bytes.extend(g.to_le_bytes());
            bytes.extend(5_u32.to_le_bytes());
            for (x, y) in ring {
                bytes.extend(x.to_le_bytes());
                bytes.extend(y.to_le_bytes());
            }
        }
        let vector = Vector::read(bytes.clone(), Kind::Areas).unwrap();
        assert_eq!(vector.containing(1., 1.).count(), 1);
        assert_eq!(vector.containing(3., 3.).count(), 0);
        assert_eq!(vector.containing(3., 2.).count(), 1);
        assert_eq!(vector.containing(21., 21.).count(), 1);
        assert_eq!(vector.containing(15., 15.).count(), 0);
        assert_eq!(vector.visible(&[Extent::WORLD]).len(), 1);
        assert_eq!(
            vector
                .properties(&vector.features[0])
                .get("feature_id")
                .and_then(Value::number),
            Some(42.)
        );
        bytes.pop();
        assert!(Vector::read(bytes, Kind::Areas).is_err());
    }
}
