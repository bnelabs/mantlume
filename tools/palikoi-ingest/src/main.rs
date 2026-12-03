//! Optional offline and cross-platform extractors for geoscience normalization.

mod coverage;
mod fetch;
mod hdf5;
mod netcdf;
mod parquet;
mod postgresql;
mod seismic;
mod shapefile;
mod sql;
mod sqlite;
#[path = "../../workbook_cells.rs"]
mod workbook_cells;
mod xlsx;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_SOURCE: u64 = 40_000_000;
const USAGE: &str = "\
palikoi-ingest sqlite DATABASE TABLE ROW_LIMIT
palikoi-ingest geopackage DATABASE TABLE ROW_LIMIT
palikoi-ingest duckdb DATABASE TABLE ROW_LIMIT
palikoi-ingest sql REQUEST.json [DATABASE_OR_ENV]
palikoi-ingest xlsx WORKBOOK FIRST_ROW LAST_ROW [SHEET ...]
palikoi-ingest netcdf FILE VARIABLE VALUE_LIMIT
palikoi-ingest parquet FILE ROW_LIMIT
palikoi-ingest shapefile GEOMETRY.shp ATTRIBUTES.dbf CRS.prj
palikoi-ingest postgresql REQUEST.json [CONNECTION_ENV_VAR]
palikoi-ingest miniseed FILE SAMPLE_LIMIT
palikoi-ingest sac FILE SAMPLE_LIMIT
palikoi-ingest segy FILE TRACE_LIMIT SAMPLE_LIMIT
palikoi-ingest coverage GEOTIFF_OR_RESPONSE_PACK OUTPUT_PACK UNITS DATUM [QUANTITY] [--band N] [--reproject bilinear|nearest]
palikoi-ingest fetch URL OUTPUT_PACK [--max-bytes N] [--pagination none|ogc-features|erddap-offset|link-next] [--max-pages N] [--page-size N] [--auth-env VAR] [--auth-header NAME] [--allow-loopback-http]";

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

fn run_coverage(args: &[String]) -> Result<String> {
    let mut positional = Vec::new();
    let mut band: Option<usize> = None;
    let mut reproject = coverage::Resampling::Bilinear;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--band" => {
                i += 1;
                band = Some(args.get(i).ok_or("Missing value for --band.")?.parse()?);
            }
            "--reproject" => {
                i += 1;
                reproject = coverage::Resampling::parse(
                    args.get(i).ok_or("Missing value for --reproject.")?,
                )?;
            }
            other if other.starts_with("--") => {
                return Err(format!("Unknown coverage option {other}.").into());
            }
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }
    if !(4..=5).contains(&positional.len()) {
        return Err(USAGE.into());
    }
    coverage::publish(
        Path::new(&positional[0]),
        Path::new(&positional[1]),
        &positional[2],
        &positional[3],
        positional.get(4).cloned(),
        band,
        reproject,
    )
}

fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let result = match args.as_slice() {
        [mode, path, table, limit] if matches!(mode.as_str(), "sqlite" | "geopackage") => {
            sqlite::extract(Path::new(path), table, limit.parse()?, mode == "geopackage")?
        }
        [mode, path, table, limit] if mode == "duckdb" => {
            sql::extract_duckdb(Path::new(path), table, limit.parse()?)?
        }
        [mode, path, target @ ..] if mode == "sql" && target.len() <= 1 => {
            sql::extract_sql(Path::new(path), target.first().map(String::as_str))?
        }
        [mode, path, first, last, sheets @ ..] if mode == "xlsx" => {
            xlsx::extract(Path::new(path), first.parse()?, last.parse()?, sheets)?
        }
        [mode, path, variable, limit] if mode == "netcdf" => {
            netcdf::extract(Path::new(path), variable, limit.parse()?)?
        }
        [mode, path, limit] if mode == "parquet" => {
            parquet::extract(Path::new(path), limit.parse()?)?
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
        [mode, path, limit] if mode == "miniseed" => {
            seismic::extract_miniseed(Path::new(path), limit.parse()?)?
        }
        [mode, path, limit] if mode == "sac" => {
            seismic::extract_sac(Path::new(path), limit.parse()?)?
        }
        [mode, path, trace_limit, sample_limit] if mode == "segy" => {
            seismic::extract_segy(Path::new(path), trace_limit.parse()?, sample_limit.parse()?)?
        }
        [mode, rest @ ..] if mode == "coverage" => {
            let report = run_coverage(rest)?;
            println!("{report}");
            return Ok(());
        }
        [mode, rest @ ..] if mode == "fetch" => {
            let (cfg, destination) = fetch::parse_cli_args(rest)?;
            fetch::capture(&cfg, Path::new(&destination))?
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
