//! Publication of decoded geographic or reprojected coverage as a verified atlas pack.

use crate::{
    experiment::label,
    json::{self, Value},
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

/// One numeric raster band in a multi-band coverage.
pub struct CoverageBand {
    pub band_index: usize,
    pub samples: Vec<f64>,
}

/// Multi-band coverage with optional native projected CRS and reprojection provenance JSON.
pub struct MultiBandCoverage {
    pub width: u32,
    pub height: u32,
    /// West, south, east, north in WGS84 degrees east-positive.
    pub bounds: [f64; 4],
    pub bands: Vec<CoverageBand>,
    pub units: String,
    pub datum: String,
    pub quantity: Option<String>,
    pub source_format: String,
    pub pixel_registration: String,
    pub algorithm: String,
    pub source_crs: String,
    pub reprojection_provenance_json: Option<String>,
}

fn encode_grid(width: u32, height: u32, samples: &[f64]) -> Result<(Vec<u8>, f64, f64), String> {
    let cells = u64::from(width) * u64::from(height);
    if !(2..=100_000).contains(&width)
        || !(2..=100_000).contains(&height)
        || cells > 5_000_000
        || samples.len() as u64 != cells
    {
        return Err(
            "Choose a coverage with 2–100000 cells per axis and up to five million cells.".into(),
        );
    }
    let mut values = Vec::with_capacity(16 + cells as usize * 8);
    values.extend_from_slice(FLOAT_GRID_MAGIC);
    values.extend_from_slice(&width.to_le_bytes());
    values.extend_from_slice(&height.to_le_bytes());
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for &sample in samples {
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
    Ok((values, display_low, display_high))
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
        let multi = MultiBandCoverage {
            width: grid.width,
            height: grid.height,
            bounds: grid.bounds,
            bands: vec![CoverageBand {
                band_index: 1,
                samples: grid.samples,
            }],
            units: grid.units,
            datum: grid.datum,
            quantity: grid.quantity,
            source_format: grid.source_format,
            pixel_registration: grid.pixel_registration,
            algorithm: grid.algorithm,
            source_crs: "EPSG:4326, raster axes longitude and latitude".into(),
            reprojection_provenance_json: None,
        };
        self.publish_multiband(multi, destination)
    }

    pub fn publish_multiband(
        self,
        grid: MultiBandCoverage,
        destination: &Path,
    ) -> Result<String, String> {
        let [west, south, east, north] = grid.bounds;
        if !(2..=100_000).contains(&grid.width)
            || !(2..=100_000).contains(&grid.height)
            || !valid_coordinate(south, west)
            || !valid_coordinate(north, east)
            || north <= south
            || east <= west
        {
            return Err("Choose a geographic coverage with 2–100000 cells per axis, up to five million total, and valid east-positive bounds.".into());
        }
        if grid.bands.is_empty() || grid.bands.len() > 32 {
            return Err("Choose a coverage with 1–32 bands.".into());
        }
        for item in [
            &grid.units,
            &grid.datum,
            &grid.source_format,
            &grid.pixel_registration,
            &grid.algorithm,
            &grid.source_crs,
        ] {
            if item.trim().is_empty() || item.len() > 2048 || item.chars().any(char::is_control) {
                return Err(
                    "Provide the coverage units, datum, CRS and input format metadata.".into(),
                );
            }
        }
        let reprojection = grid
            .reprojection_provenance_json
            .as_deref()
            .map(json::parse)
            .transpose()?;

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
            ("reprojection", reprojection.unwrap_or(Value::Null)),
        ]);

        let single = grid.bands.len() == 1;
        let mut layers = Vec::with_capacity(grid.bands.len());
        let mut files: Vec<(String, Vec<u8>)> = Vec::with_capacity(grid.bands.len() + 1);
        files.push((INGEST_SOURCE_FILE.into(), self.bytes));

        for band in &grid.bands {
            let (values, display_low, display_high) =
                encode_grid(grid.width, grid.height, &band.samples)?;
            let layer_id = if single {
                "coverage".to_owned()
            } else {
                format!("band-{}", band.band_index)
            };
            let file_name = if single {
                "coverage.mlg".to_owned()
            } else {
                format!("band-{}.mlg", band.band_index)
            };
            let title = if single {
                "Geographic coverage".to_owned()
            } else {
                format!("Coverage band {}", band.band_index)
            };
            let layer = Value::object([
                ("id", layer_id.into()),
                ("title", title.into()),
                ("kind", "grid".into()),
                ("file", file_name.clone().into()),
                ("file_sha256", sha256_hex(&values).into()),
                ("source", self.name.as_str().into()),
                ("source_url", source_url.as_str().into()),
                ("source_crs", grid.source_crs.as_str().into()),
                ("license", "Unreported by the import command".into()),
                ("coverage", "Original or reprojected coverage extent".into()),
                ("scale", "Native coverage resolution".into()),
                (
                    "description",
                    "Original coverage and floating-point samples with cell-edge bounds".into(),
                ),
                ("units", grid.units.as_str().into()),
                ("datum", grid.datum.as_str().into()),
                (
                    "quantity",
                    grid.quantity.as_deref().map_or(Value::Null, Value::from),
                ),
                ("band_index", (band.band_index as f64).into()),
                ("band_count", (grid.bands.len() as f64).into()),
                ("display_low", display_low.into()),
                ("display_high", display_high.into()),
                (
                    "bounds_east_degrees",
                    Value::Array(grid.bounds.map(Value::from).to_vec()),
                ),
                ("publisher_response", response.clone()),
            ]);
            layers.push(layer);
            files.push((file_name, values));
        }

        let id = sha256_hex(Value::Array(layers.clone()).encode().as_bytes());
        let manifest = Value::object([
            ("format", "mantlume-atlas/1".into()),
            ("title", self.name.into()),
            ("id", format!("coverage-{}", &id[..24]).into()),
            ("version", "1.0.0".into()),
            ("body", "Earth".into()),
            ("coordinates", "geographic-east-positive".into()),
            ("layers", Value::Array(layers)),
        ]);

        let inventory = super::write_pack(
            destination,
            &manifest,
            files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
            || Pack::open(destination)?.verify(),
        )?;
        Ok(inventory.encode())
    }
}
