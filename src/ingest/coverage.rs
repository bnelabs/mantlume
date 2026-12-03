//! Publication of decoded north-up geographic coverage as a verified atlas pack.

use crate::{
    experiment::label,
    json::Value,
    packs::{
        FLOAT_GRID_MAGIC, Pack, public_data::INGEST_SOURCE_FILE, sha256_hex, valid_coordinate,
    },
};
use std::path::Path;

/// Original local coverage file or verified HTTP response.
pub struct CoverageSource {
    bytes: Vec<u8>,
    http: Option<Value>,
    name: String,
}

/// Latitude/longitude bounds are cell edges, and samples are west-to-east, north-to-south.
pub struct GeographicCoverage {
    pub width: u32,
    pub height: u32,
    /// West, south, east, north in degrees east-positive.
    pub bounds: [f64; 4],
    /// Use NaN for a missing cell. Other samples retain their decoded physical values.
    pub samples: Vec<f64>,
    pub units: String,
    pub datum: String,
    pub quantity: Option<String>,
    pub source_format: String,
    pub pixel_registration: String,
    pub algorithm: String,
}

impl CoverageSource {
    pub fn open(path: &Path) -> Result<Self, String> {
        let source = super::read_source(path)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Choose a coverage source with a UTF-8 filename.")?;
        Ok(Self {
            bytes: source.bytes,
            http: source.http,
            name: name.to_owned(),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn publish(self, grid: GeographicCoverage, destination: &Path) -> Result<String, String> {
        let cells = u64::from(grid.width) * u64::from(grid.height);
        let [west, south, east, north] = grid.bounds;
        if !(2..=100_000).contains(&grid.width)
            || !(2..=100_000).contains(&grid.height)
            || cells > 5_000_000
            || grid.samples.len() as u64 != cells
            || !valid_coordinate(south, west)
            || !valid_coordinate(north, east)
            || north <= south
            || east <= west
        {
            return Err("Choose a geographic coverage with 2–100000 cells per axis, up to five million total, and valid east-positive bounds.".into());
        }
        for item in [
            &grid.units,
            &grid.datum,
            &grid.source_format,
            &grid.pixel_registration,
            &grid.algorithm,
        ] {
            if item.trim().is_empty() || item.len() > 2048 || item.chars().any(char::is_control) {
                return Err("Provide the coverage units, datum and input format metadata.".into());
            }
        }
        let mut values = Vec::with_capacity(16 + cells as usize * 8);
        values.extend_from_slice(FLOAT_GRID_MAGIC);
        values.extend_from_slice(&grid.width.to_le_bytes());
        values.extend_from_slice(&grid.height.to_le_bytes());
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for sample in grid.samples {
            if sample.is_infinite() {
                return Err("A coverage contains an infinite cell value.".into());
            }
            if sample.is_finite() {
                low = low.min(sample);
                high = high.max(sample);
            }
            let canonical = if sample.is_nan() { f64::NAN } else { sample };
            values.extend_from_slice(&canonical.to_le_bytes());
        }
        if !low.is_finite() {
            return Err("The coverage contains no measured cells.".into());
        }
        let (display_low, display_high) = if high > low {
            (low, high)
        } else {
            let pad = low.abs().max(1.0) * 0.01;
            (low - pad, high + pad)
        };
        let digest = sha256_hex(&self.bytes);
        let source_url = self
            .http
            .as_ref()
            .and_then(|http| label(http, "response_url").ok())
            .unwrap_or("local source file")
            .to_owned();
        let response = Value::object([
            ("file", INGEST_SOURCE_FILE.into()),
            ("sha256", digest.as_str().into()),
            ("original_filename", self.name.as_str().into()),
            ("source_format", grid.source_format.into()),
            ("algorithm", grid.algorithm.into()),
            ("pixel_registration", grid.pixel_registration.into()),
            ("http_response", self.http.unwrap_or(Value::Null)),
        ]);
        let layer = Value::object([
            ("id", "coverage".into()),
            ("title", "Geographic coverage".into()),
            ("kind", "grid".into()),
            ("file", "coverage.mlg".into()),
            ("file_sha256", sha256_hex(&values).into()),
            ("source", self.name.as_str().into()),
            ("source_url", source_url.into()),
            (
                "source_crs",
                "EPSG:4326, raster axes longitude and latitude".into(),
            ),
            ("license", "Unreported by the import command".into()),
            ("coverage", "Original geographic grid extent".into()),
            ("scale", "Native coverage resolution".into()),
            (
                "description",
                "Original coverage and floating-point samples with cell-edge bounds".into(),
            ),
            ("units", grid.units.into()),
            ("datum", grid.datum.into()),
            ("quantity", grid.quantity.map_or(Value::Null, Value::from)),
            ("display_low", display_low.into()),
            ("display_high", display_high.into()),
            (
                "bounds_east_degrees",
                Value::Array(grid.bounds.map(Value::from).to_vec()),
            ),
            ("publisher_response", response),
        ]);
        let id = sha256_hex(layer.encode().as_bytes());
        let manifest = Value::object([
            ("format", "mantlume-atlas/1".into()),
            ("title", self.name.into()),
            ("id", format!("coverage-{}", &id[..24]).into()),
            ("version", "1.0.0".into()),
            ("body", "Earth".into()),
            ("coordinates", "geographic-east-positive".into()),
            ("layers", Value::Array(vec![layer])),
        ]);
        let inventory = super::write_pack(
            destination,
            &manifest,
            [
                (INGEST_SOURCE_FILE, self.bytes.as_slice()),
                ("coverage.mlg", values.as_slice()),
            ],
            || Pack::open(destination)?.verify(),
        )?;
        Ok(inventory.encode())
    }
}
