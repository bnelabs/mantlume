//! Optional offline extractors for before geoscience normalization.

mod coverage;
mod netcdf;
mod postgresql;
mod shapefile;
mod sqlite;
#[path = "../../workbook_cells.rs"]
mod workbook_cells;
mod xlsx;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_SOURCE: u64 = 40_000_000;
const USAGE: &str = "palikoi-ingest sqlite DATABASE TABLE ROW_LIMIT\npalikoi-ingest geopackage DATABASE TABLE ROW_LIMIT\npalikoi-ingest xlsx WORKBOOK FIRST_ROW LAST_ROW [SHEET ...]\npalikoi-ingest netcdf FILE VARIABLE VALUE_LIMIT\npalikoi-ingest shapefile GEOMETRY.shp ATTRIBUTES.dbf CRS.prj\npalikoi-ingest postgresql REQUEST.json [CONNECTION_ENV_VAR]\npalikoi-ingest coverage GEOTIFF_OR_RESPONSE_PACK OUTPUT_PACK UNITS DATUM [QUANTITY]";

fn source(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SOURCE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE {
        return Err("Choose an input file of at most 40 MB.".into());
    }
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn receipt(algorithm: &str, input: &str, data: Value) -> Result<Value> {
    Ok(json!({
        "format": "palikoi-external-data-extract/1",
        "algorithm": algorithm,
        "source_sha256": input,
        "data_sha256": digest(&serde_json::to_vec(&data)?),
        "data": data,
    }))
}

fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let result = match args.as_slice() {
        [mode, path, table, limit] if matches!(mode.as_str(), "sqlite" | "geopackage") => {
            sqlite::extract(Path::new(path), table, limit.parse()?, mode == "geopackage")?
        }
        [mode, path, first, last, sheets @ ..] if mode == "xlsx" => {
            xlsx::extract(Path::new(path), first.parse()?, last.parse()?, sheets)?
        }
        [mode, path, variable, limit] if mode == "netcdf" => {
            netcdf::extract(Path::new(path), variable, limit.parse()?)?
        }
        [mode, shp, dbf, prj] if mode == "shapefile" => {
            shapefile::extract(Path::new(shp), Path::new(dbf), Path::new(prj))?
        }
        [mode, path, setting @ ..] if mode == "postgresql" && setting.len() <= 1 => {
            postgresql::extract(
                Path::new(path),
                setting
                    .first()
                    .map_or("PALIKOI_DATABASE_URL", String::as_str),
            )?
        }
        [mode, path, destination, units, datum, quantity @ ..]
            if mode == "coverage" && quantity.len() <= 1 =>
        {
            let report = coverage::publish(
                Path::new(path),
                Path::new(destination),
                units,
                datum,
                quantity.first().cloned(),
            )?;
            println!("{report}");
            return Ok(());
        }
        [help] if matches!(help.as_str(), "--help" | "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Palikoi Ingest: {error}");
        std::process::exit(1);
    }
}
