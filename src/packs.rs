pub(crate) mod age_table;
pub(crate) mod catalog;
pub(crate) mod geochronology;
pub(crate) mod georoc;
pub(crate) mod literature;
pub(crate) mod plate_model;
mod plate_rotation;
pub(crate) mod plate_topology;
pub(crate) mod point_import;
pub(crate) mod profile;
pub(crate) mod public_data;
pub(crate) mod sha256;
mod spatial_index;
pub(crate) mod subsurface;
pub(crate) use sha256::hex as sha256_hex;

use crate::data::Body;
use crate::json::{self, Value};
use crate::scalar_math::ScalarMath;
use spatial_index::SpatialIndex;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

const VECTOR_MAGIC: &[u8; 8] = b"MTLV001\n";
const GRID_MAGIC: &[u8; 8] = b"MTLG001\n";
pub(crate) const FLOAT_GRID_MAGIC: &[u8; 8] = b"MTLG002\n";
const MIB: u64 = 1024 * 1024;
const MAX_LAYER_BYTES: u64 = 960 * MIB;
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
    manifest_stamp: FileStamp,
    content_pin: OnceLock<Result<Value, String>>,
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
    publisher_response: Option<public_data::PublisherResponse>,
    expected_sha256: Option<String>,
    #[cfg(target_os = "macos")]
    pub default_enabled: bool,
    pub kind: Kind,
    body: Body,
    file: PathBuf,
    source_path: PathBuf,
    stamp: FileStamp,
    grid_metadata: Option<Value>,
    contents: OnceLock<Result<LayerContents, String>>,
}

struct LayerContents {
    dataset: Dataset,
    dated_samples: Vec<geochronology::DatedSample>,
    boreholes: Vec<subsurface::Borehole>,
    sha256: OnceLock<String>,
}

pub enum Dataset {
    Vector(Vector),
    Grid(Grid),
}

pub struct Vector {
    bytes: Vec<u8>,
    pub features: Vec<Feature>,
    pub kind: Kind,
    index: SpatialIndex,
    vertices: usize,
}

pub struct Feature {
    pub id: u32,
    #[cfg(target_os = "macos")]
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

#[derive(Clone, Copy, PartialEq)]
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
}

pub struct Grid {
    bytes: Vec<u8>,
    floating_samples: bool,
    bounds: Option<Extent>,
    pub width: usize,
    pub height: usize,
    pub units: String,
    pub datum: String,
    pub quantity: Option<String>,
    pub scale: f64,
    pub offset: f64,
    #[cfg(target_os = "macos")]
    pub display_low: f64,
    #[cfg(target_os = "macos")]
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

#[derive(PartialEq, Eq)]
struct FileStamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn read(path: &Path, max: u64) -> Result<Self, String> {
        let metadata =
            fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Self::from_metadata(path, metadata, max)
    }

    fn from_metadata(path: &Path, metadata: fs::Metadata, max: u64) -> Result<Self, String> {
        if !metadata.is_file() {
            return Err(format!("{} must be a regular file.", path.display()));
        }
        if metadata.len() > max {
            return Err(format!(
                "{} exceeds the supported pack file size.",
                path.display()
            ));
        }
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    fn matches(&self, path: &Path, max: u64) -> bool {
        Self::read(path, max).is_ok_and(|current| current == *self)
    }

    fn add_to_pack(&self, total_bytes: &mut u64) -> Result<(), String> {
        *total_bytes = total_bytes
            .checked_add(self.length)
            .ok_or("Pack size overflow.")?;
        if *total_bytes > MAX_PACK_BYTES {
            return Err("Split the data into packs totaling at most 2 GiB per manifest.".into());
        }
        Ok(())
    }
}

pub(crate) fn read_at_most(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let stamp = FileStamp::read(path, max)?;
    read_stamped_file(path, &stamp, max)
}

fn read_stamped_file(path: &Path, stamp: &FileStamp, max: u64) -> Result<Vec<u8>, String> {
    let mut file = fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let changed = || {
        format!(
            "{} changed while reading the pack. Reopen the pack and retry.",
            path.display()
        )
    };
    let file_stamp = |file: &fs::File| {
        FileStamp::from_metadata(
            path,
            file.metadata().map_err(|error| error.to_string())?,
            max,
        )
    };
    if file_stamp(&file)? != *stamp {
        return Err(changed());
    }
    let mut bytes = Vec::with_capacity(stamp.length as usize);
    (&mut file)
        .take(stamp.length + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != stamp.length || file_stamp(&file)? != *stamp {
        return Err(changed());
    }
    Ok(bytes)
}

fn manifest_path(path: &Path) -> Result<PathBuf, String> {
    let file = if path.is_dir() {
        path.join("manifest.json")
    } else {
        path.to_path_buf()
    };
    fs::canonicalize(&file).map_err(|error| format!("{}: {error}", file.display()))
}

pub(crate) fn open_manifests(paths: &[PathBuf]) -> Result<Vec<Pack>, String> {
    paths.iter().map(|path| Pack::open(path)).collect()
}

impl Pack {
    pub fn open(path: &Path) -> Result<Self, String> {
        let manifest = manifest_path(path)?;
        let folder = manifest
            .parent()
            .ok_or("A pack manifest needs a directory.")?;
        let manifest_stamp = FileStamp::read(&manifest, MIB)?;
        let bytes = read_stamped_file(&manifest, &manifest_stamp, MIB)?;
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
            manifest_stamp,
            content_pin: OnceLock::new(),
        })
    }

    pub(crate) fn is_current(&self, configured_path: &Path) -> bool {
        manifest_path(configured_path).is_ok_and(|path| path == self.path)
            && self.manifest_stamp.matches(&self.path, MIB)
            && self.layers.iter().all(Layer::is_current)
            && self
                .plate_model
                .as_ref()
                .is_none_or(plate_model::Model::is_current)
    }

    pub(crate) fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    pub(crate) fn content_pin(&self) -> Result<&Value, String> {
        self.content_pin
            .get_or_init(|| {
                let layers = self
                    .layers
                    .iter()
                    .map(|layer| Ok((layer.id.as_str(), layer.digest()?.into())))
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Value::object([
                    ("body", self.body.name().into()),
                    ("id", self.id.as_str().into()),
                    ("version", self.version.as_str().into()),
                    ("manifest_sha256", self.manifest_sha256.as_str().into()),
                    ("layers", Value::object(layers)),
                ]))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn metadata_with_layers(&self, layers: Vec<Value>) -> Value {
        let mut fields = vec![
            ("id", self.id.as_str().into()),
            ("title", self.title.as_str().into()),
            ("version", self.version.as_str().into()),
            ("body", self.body.name().into()),
            ("layers", Value::Array(layers)),
        ];
        if let Some(model) = &self.plate_model {
            fields.push(("plate_model", model.metadata().clone()));
        }
        Value::object(fields)
    }

    /// Describe declared layers without reading their payloads.
    pub fn summary(&self) -> Value {
        self.metadata_with_layers(self.layers.iter().map(Layer::summary).collect())
    }

    pub fn metadata(&self) -> Result<Value, String> {
        let layers = self
            .layers
            .iter()
            .map(Layer::metadata)
            .collect::<Result<_, _>>()?;
        Ok(self.metadata_with_layers(layers))
    }

    pub(crate) fn verify(&self) -> Result<Value, String> {
        let metadata = self.metadata()?;
        if let Some(model) = &self.plate_model {
            model.verify()?;
        }
        Ok(metadata)
    }

    pub(crate) fn reconstruction_model(&self) -> Result<&plate_model::Model, String> {
        self.plate_model
            .as_ref()
            .ok_or_else(|| format!("Pack {} has no Earth plate reconstruction model.", self.id))
    }

    pub fn inspect(&self, lat: f64, lon: f64) -> Result<Value, String> {
        let exact = self
            .layers
            .iter()
            .map(|layer| layer.at(lat, lon))
            .collect::<Result<_, _>>()?;
        Ok(Value::object([
            ("pack", self.id.as_str().into()),
            ("version", self.version.as_str().into()),
            ("body", self.body.name().into()),
            ("latitude", lat.into()),
            ("longitude", lon.into()),
            ("layers", Value::Array(exact)),
        ]))
    }

    pub(crate) fn layer(&self, layer_id: &str) -> Result<&Layer, String> {
        self.layers
            .iter()
            .find(|layer| layer.id == layer_id)
            .ok_or_else(|| format!("Pack {} has no layer {layer_id}.", self.id))
    }

    pub fn feature(&self, layer_id: &str, feature_id: u32) -> Result<Value, String> {
        let Dataset::Vector(vector) = self.layer(layer_id)?.dataset()? else {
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
        let source_path = folder.join(relative);
        let file = fs::canonicalize(&source_path).map_err(|e| format!("Layer {id}: {e}"))?;
        if file.parent() != Some(folder) {
            return Err("Keep layer files inside the pack folder.".into());
        }
        let stamp = FileStamp::read(&file, MAX_LAYER_BYTES)?;
        stamp.add_to_pack(total_bytes)?;
        let kind = Kind::parse(required(entry, "kind")?)?;
        let record_schema = entry
            .get("record_schema")
            .map(|_| required(entry, "record_schema").map(str::to_owned))
            .transpose()?;
        let publisher_response = entry
            .get("publisher_response")
            .map(|response| public_data::PublisherResponse::open(folder, response, total_bytes))
            .transpose()?;
        let expected_sha256 = entry
            .get("file_sha256")
            .map(|value| {
                value
                    .text()
                    .filter(|digest| {
                        digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                    .map(str::to_owned)
                    .ok_or("Expected a layer SHA-256 digest.")
            })
            .transpose()?;
        Ok(Self {
            id,
            kind,
            body,
            file,
            source_path,
            stamp,
            grid_metadata: (kind == Kind::Grid).then(|| entry.clone()),
            contents: OnceLock::new(),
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
            expected_sha256,
            #[cfg(target_os = "macos")]
            default_enabled: matches!(entry.get("default_enabled"), Some(Value::Bool(true))),
        })
    }

    fn is_current(&self) -> bool {
        !self.contents.get().is_some_and(Result::is_err)
            && fs::canonicalize(&self.source_path).is_ok_and(|path| path == self.file)
            && self.stamp.matches(&self.file, MAX_LAYER_BYTES)
            && self
                .publisher_response
                .as_ref()
                .is_none_or(public_data::PublisherResponse::is_current)
    }

    fn load(&self) -> Result<LayerContents, String> {
        if !fs::canonicalize(&self.source_path).is_ok_and(|path| path == self.file) {
            return Err("The layer path changed. Reopen the pack and retry.".into());
        }
        let bytes = read_stamped_file(&self.file, &self.stamp, MAX_LAYER_BYTES)?;
        if self
            .expected_sha256
            .as_ref()
            .is_some_and(|expected| sha256::hex(&bytes) != *expected)
        {
            return Err(format!("Layer {} differs from its SHA-256 pin.", self.id));
        }
        let dataset = match &self.grid_metadata {
            Some(entry) => Dataset::Grid(Grid::read(bytes, entry)?),
            None => Dataset::Vector(Vector::read(bytes, self.kind)?),
        };
        let response = self
            .publisher_response
            .as_ref()
            .map(public_data::PublisherResponse::verify)
            .transpose()?;
        let dated_samples = match self.record_schema.as_deref() {
            Some(schema @ (geochronology::FORMAT | geochronology::EXCHANGE_FORMAT)) => {
                geochronology::read(self.body, &dataset, schema)?
            }
            _ => Vec::new(),
        };
        let boreholes = match self.record_schema.as_deref() {
            Some(schema @ (subsurface::SCHEMA | subsurface::INDEX_SCHEMA)) => {
                subsurface::read(self.body, &dataset, schema, response)?
            }
            _ => Vec::new(),
        };
        Ok(LayerContents {
            dataset,
            dated_samples,
            boreholes,
            sha256: OnceLock::new(),
        })
    }

    fn contents(&self) -> Result<&LayerContents, String> {
        self.contents
            .get_or_init(|| {
                self.load()
                    .map_err(|error| format!("Layer {}: {error}", self.id))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn dataset(&self) -> Result<&Dataset, String> {
        Ok(&self.contents()?.dataset)
    }

    pub(crate) fn dated_samples(&self) -> Result<&[geochronology::DatedSample], String> {
        if !matches!(
            self.record_schema.as_deref(),
            Some(geochronology::FORMAT | geochronology::EXCHANGE_FORMAT)
        ) {
            return Ok(&[]);
        }
        Ok(&self.contents()?.dated_samples)
    }

    pub(crate) fn boreholes(&self) -> Result<&[subsurface::Borehole], String> {
        Ok(&self.contents()?.boreholes)
    }

    pub(crate) fn digest(&self) -> Result<&str, String> {
        let contents = self.contents()?;
        let bytes = match &contents.dataset {
            Dataset::Vector(data) => &data.bytes,
            Dataset::Grid(data) => &data.bytes,
        };
        Ok(contents.sha256.get_or_init(|| sha256::hex(bytes)))
    }

    fn summary_fields(&self) -> Vec<(&'static str, Value)> {
        let mut fields = vec![
            ("id", self.id.as_str().into()),
            ("title", self.title.as_str().into()),
            ("kind", self.kind.name().into()),
            ("source", self.source.as_str().into()),
            ("source_url", self.source_url.as_str().into()),
            ("source_crs", self.source_crs.as_str().into()),
            ("license", self.license.as_str().into()),
            ("coverage", self.coverage.as_str().into()),
            ("scale", self.scale.as_str().into()),
            ("description", self.description.as_str().into()),
        ];
        if let Some(schema) = &self.record_schema {
            fields.push(("record_schema", schema.as_str().into()));
        }
        if let Some(response) = &self.publisher_response {
            fields.push(("publisher_response", response.metadata().clone()));
        }
        if let Some(product) = &self.source_product {
            fields.push(("source_product", product.as_str().into()));
        }
        fields
    }

    fn summary(&self) -> Value {
        Value::object(self.summary_fields())
    }

    pub fn metadata(&self) -> Result<Value, String> {
        let contents = self.contents()?;
        let stats = match &contents.dataset {
            Dataset::Vector(data) => Value::object([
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
                Value::Object(stats)
            }
        };
        let mut fields = self.summary_fields();
        fields.push(("stats", stats));
        if !contents.dated_samples.is_empty() {
            fields.push((
                "dated_samples",
                (contents.dated_samples.len() as f64).into(),
            ));
        }
        Ok(Value::object(fields))
    }

    pub fn at(&self, lat: f64, lon: f64) -> Result<Value, String> {
        self.at_with_math(lat, lon, ScalarMath::Legacy)
    }

    pub(crate) fn at_with_math(
        &self,
        lat: f64,
        lon: f64,
        math: ScalarMath,
    ) -> Result<Value, String> {
        let values = match self.dataset()? {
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
        Ok(Value::object([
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
        let bytes = self
            .take(4)?
            .first_chunk::<4>()
            .ok_or("Truncated pack layer integer.")?;
        Ok(u32::from_le_bytes(*bytes))
    }
}

fn position(bytes: &[u8; 16]) -> (f64, f64) {
    let coordinates = bytes.as_chunks::<8>().0;
    (
        f64::from_le_bytes(coordinates[0]),
        f64::from_le_bytes(coordinates[1]),
    )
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
            let _rgb = scan.take(4)?;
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
                #[cfg(target_os = "macos")]
                color: [_rgb[0], _rgb[1], _rgb[2]],
                extent,
                attributes,
                parts,
            });
        }
        if scan.pos != bytes.len() {
            return Err("Unexpected trailing vector layer data.".into());
        }
        let index = SpatialIndex::build(&features);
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
            .map(position)
    }

    pub fn properties(&self, feature: &Feature) -> Value {
        let attributes = self
            .bytes
            .get(feature.attributes.clone())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| json::parse(text).ok())
            .unwrap_or(Value::Null);
        Value::object([
            ("feature_id", f64::from(feature.id).into()),
            ("has_geometry", Value::Bool(!feature.parts.is_empty())),
            ("attributes", attributes),
        ])
    }

    pub fn visible(&self, views: &[Extent]) -> Vec<&Feature> {
        if views == [Extent::WORLD] {
            return self.features.iter().collect();
        }
        self.index
            .candidates(views)
            .into_iter()
            .map(|index| &self.features[index])
            .filter(|feature| views.iter().any(|view| feature.extent.intersects(*view)))
            .collect()
    }

    pub(crate) fn containing(&self, lat: f64, lon: f64) -> impl Iterator<Item = &Feature> {
        let site = Extent {
            west: lon,
            east: lon,
            south: lat,
            north: lat,
        };
        self.index
            .candidates(&[site])
            .into_iter()
            .map(|index| &self.features[index])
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
        let floating_samples = match reader.take(8)? {
            magic if magic == GRID_MAGIC => false,
            magic if magic == FLOAT_GRID_MAGIC => true,
            _ => return Err("Unrecognized grid layer format.".into()),
        };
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
                .and_then(|p| p.checked_mul(if floating_samples { 8 } else { 2 }))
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
            floating_samples,
            bounds,
            width,
            height,
            scale,
            offset,
            #[cfg(target_os = "macos")]
            display_low,
            #[cfg(target_os = "macos")]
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
        self.native_cell(x, y)
    }

    pub(crate) fn native_cell(&self, column: usize, row: usize) -> Option<GridCell> {
        if column >= self.width || row >= self.height {
            return None;
        }
        let index = row * self.width + column;
        let value = if self.floating_samples {
            let start = 16 + 8 * index;
            let value = f64::from_le_bytes(*self.bytes.get(start..)?.first_chunk::<8>()?);
            value.is_finite().then_some(value)
        } else {
            let start = 16 + 2 * index;
            let value = i16::from_le_bytes(*self.bytes.get(start..)?.first_chunk::<2>()?);
            (value != i16::MIN).then_some(f64::from(value))
        };
        Some(GridCell {
            column,
            row,
            value: value.map(|value| value * self.scale + self.offset),
        })
    }

    pub(crate) fn geographic_bounds(&self) -> Extent {
        self.bounds.unwrap_or(Extent {
            west: -180.0,
            east: 180.0,
            south: -90.0,
            north: 90.0,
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
    let directory = file
        .parent()
        .ok_or("Unable to locate the atlas settings folder.")?;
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
