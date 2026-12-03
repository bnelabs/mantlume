//! Discovery and delegation to the optional `palikoi-ingest` companion binary,
//! plus digest-approved remote fetch previews.

use crate::{
    experiment::{fields, label},
    json::{self, Value},
    packs::sha256_hex,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const EXTRACT_MODES: &[&str] = &[
    "xlsx",
    "sqlite",
    "geopackage",
    "duckdb",
    "sql",
    "shapefile",
    "netcdf",
    "parquet",
    "postgresql",
    "miniseed",
    "sac",
    "segy",
    "coverage",
];

pub(crate) fn locate() -> Result<PathBuf, String> {
    if let Some(env_bin) = std::env::var_os("PALIKOI_INGEST_BIN") {
        let candidate = PathBuf::from(env_bin);
        if candidate.is_file() {
            return Ok(candidate);
        }
        return Err(format!(
            "PALIKOI_INGEST_BIN does not point to an executable file: {}",
            candidate.display()
        ));
    }
    let exe_name = if cfg!(windows) {
        "palikoi-ingest.exe"
    } else {
        "palikoi-ingest"
    };
    if let Ok(current) = std::env::current_exe()
        && let Some(sibling) = current.parent().map(|dir| dir.join(exe_name))
        && sibling.is_file()
    {
        return Ok(sibling);
    }
    Err("Install the palikoi-ingest companion alongside palikoi or set PALIKOI_INGEST_BIN.".into())
}

pub(crate) fn extract(args: &[String]) -> Result<Value, String> {
    let Some(mode) = args.first().map(String::as_str) else {
        return Err(
            "Provide an extraction mode: xlsx, sqlite, geopackage, duckdb, sql, shapefile, netcdf, parquet, postgresql, or coverage."
                .into(),
        );
    };
    if !EXTRACT_MODES.contains(&mode) {
        return Err(format!(
            "Unsupported palikoi-ingest extraction mode {mode}."
        ));
    }
    let bin = locate()?;
    let output = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|err| format!("Failed to run {}: {err}", bin.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            format!(
                "palikoi-ingest {mode} exited with status {}.",
                output.status
            )
        } else {
            msg.to_owned()
        });
    }
    let stdout = std::str::from_utf8(&output.stdout)
        .map_err(|_| "palikoi-ingest output was not valid UTF-8.")?;
    json::parse(stdout.trim())
}

pub(crate) fn extract_for_mcp(args: &[String]) -> Result<Value, String> {
    let mode = args.first().map(String::as_str).unwrap_or("");
    let raw = extract(args)?;
    if mode != "coverage" {
        return Ok(raw);
    }
    let source_sha = raw
        .get("layers")
        .and_then(|v| match v {
            Value::Array(items) => items.first(),
            _ => None,
        })
        .and_then(|layer| layer.get("publisher_response"))
        .and_then(|resp| resp.get("sha256"))
        .and_then(Value::text)
        .unwrap_or("")
        .to_owned();
    let algo = raw
        .get("layers")
        .and_then(|v| match v {
            Value::Array(items) => items.first(),
            _ => None,
        })
        .and_then(|layer| layer.get("publisher_response"))
        .and_then(|resp| resp.get("algorithm"))
        .and_then(Value::text)
        .unwrap_or("geotiff-coverage-pack/1")
        .to_owned();
    Ok(Value::object([
        ("format", "palikoi-external-data-extract/1".into()),
        ("algorithm", algo.into()),
        ("source_sha256", source_sha.into()),
        ("data", raw),
    ]))
}

struct FetchPlan {
    url: String,
    destination: String,
    max_bytes: u64,
    pagination: String,
    max_pages: u64,
    page_size: u64,
    auth_env: Option<String>,
    auth_header: Option<String>,
}

impl FetchPlan {
    fn from_value(request: &Value) -> Result<Self, String> {
        fields(
            request,
            "remote dataset fetch request",
            &[
                "url",
                "destination",
                "max_bytes",
                "pagination",
                "max_pages",
                "page_size",
                "auth_env",
                "auth_header",
                "approve_sha256",
            ],
        )?;
        let url = label(request, "url")?.to_owned();
        if !url.starts_with("https://") || url.len() > 8192 || url.chars().any(char::is_control) {
            return Err("Enter a valid https:// URL of at most 8192 bytes.".into());
        }
        let destination = label(request, "destination")?.to_owned();
        let max_bytes = request
            .get("max_bytes")
            .map(|v| {
                v.u64()
                    .filter(|&n| (1..=super::remote::MAX_CAPTURE_BYTES).contains(&n))
                    .ok_or("max_bytes must be between 1 and 268435456 (256 MiB).")
            })
            .transpose()?
            .unwrap_or(super::SOURCE_LIMIT);
        let pagination = request
            .get("pagination")
            .and_then(Value::text)
            .unwrap_or("none")
            .to_owned();
        if !matches!(
            pagination.as_str(),
            "none" | "ogc-features" | "erddap-offset" | "link-next"
        ) {
            return Err(
                "Choose none, ogc-features, erddap-offset, or link-next for pagination.".into(),
            );
        }
        let max_pages = request
            .get("max_pages")
            .map(|v| {
                v.u64()
                    .filter(|&n| (1..=1000).contains(&n))
                    .ok_or("max_pages must be between 1 and 1000.")
            })
            .transpose()?
            .unwrap_or(50);
        let page_size = request
            .get("page_size")
            .map(|v| {
                v.u64()
                    .filter(|&n| (1..=10_000).contains(&n))
                    .ok_or("page_size must be between 1 and 10000.")
            })
            .transpose()?
            .unwrap_or(100);
        let auth_env = request
            .get("auth_env")
            .map(|_| label(request, "auth_env").map(str::to_owned))
            .transpose()?;
        if let Some(env_name) = &auth_env
            && !env_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err("auth_env must be an ASCII alphanumeric/underscore variable name.".into());
        }
        let auth_header = request
            .get("auth_header")
            .map(|_| label(request, "auth_header").map(str::to_owned))
            .transpose()?;
        Ok(Self {
            url,
            destination,
            max_bytes,
            pagination,
            max_pages,
            page_size,
            auth_env,
            auth_header,
        })
    }

    fn canonical_plan(&self) -> Value {
        Value::object([
            ("url", self.url.as_str().into()),
            ("destination", self.destination.as_str().into()),
            ("max_bytes", (self.max_bytes as f64).into()),
            ("pagination", self.pagination.as_str().into()),
            ("max_pages", (self.max_pages as f64).into()),
            ("page_size", (self.page_size as f64).into()),
            (
                "auth_env",
                self.auth_env.as_deref().map_or(Value::Null, Value::from),
            ),
            (
                "auth_header",
                self.auth_header.as_deref().map_or(Value::Null, Value::from),
            ),
            ("secrets_persisted", Value::Bool(false)),
        ])
    }

    fn to_cli_args(&self) -> Vec<String> {
        let mut args = vec![
            "fetch".to_owned(),
            self.url.clone(),
            self.destination.clone(),
            "--max-bytes".to_owned(),
            self.max_bytes.to_string(),
            "--pagination".to_owned(),
            self.pagination.clone(),
            "--max-pages".to_owned(),
            self.max_pages.to_string(),
            "--page-size".to_owned(),
            self.page_size.to_string(),
        ];
        if let Some(env) = &self.auth_env {
            args.push("--auth-env".to_owned());
            args.push(env.clone());
        }
        if let Some(hdr) = &self.auth_header {
            args.push("--auth-header".to_owned());
            args.push(hdr.clone());
        }
        args
    }
}

pub(crate) fn fetch_preview(request: &Value) -> Result<Value, String> {
    let plan = FetchPlan::from_value(request)?;
    let canonical = plan.canonical_plan();
    let digest = sha256_hex(canonical.encode().as_bytes());
    Ok(Value::object([
        ("format", "palikoi-fetch-preview/1".into()),
        ("approved", Value::Bool(false)),
        ("plan_sha256", digest.into()),
        ("plan", canonical),
    ]))
}

pub(crate) fn fetch_execute(request: &Value, approve_sha256: &str) -> Result<Value, String> {
    let preview = fetch_preview(request)?;
    let expected = label(&preview, "plan_sha256")?;
    if approve_sha256 != expected {
        return Err(format!(
            "Fetch approval digest mismatch: expected {expected}, got {approve_sha256}."
        ));
    }
    let plan = FetchPlan::from_value(request)?;
    let dest = Path::new(&plan.destination);
    let simple = plan.pagination == "none"
        && plan.auth_env.is_none()
        && plan.auth_header.is_none()
        && plan.max_bytes <= super::SOURCE_LIMIT;

    let bin = locate();
    match bin {
        Ok(exe) => {
            let output = Command::new(&exe)
                .args(plan.to_cli_args())
                .output()
                .map_err(|err| format!("Failed to run {}: {err}", exe.display()))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(stderr.trim().to_owned());
            }
            super::verify(dest)
        }
        Err(_) if simple && cfg!(target_os = "macos") => {
            super::remote::capture(&plan.url, dest)?;
            super::verify(dest)
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn fetch_cli(args: &[String]) -> Result<Value, String> {
    let [url, destination, rest @ ..] = args else {
        return Err(
            "Usage: palikoi ingest fetch HTTPS_URL OUTPUT_PACK [--max-bytes N] [--pagination MODE] [--max-pages N] [--page-size N] [--auth-env VAR] [--auth-header NAME]"
                .into(),
        );
    };
    if rest.is_empty() && cfg!(target_os = "macos") && locate().is_err() {
        return super::remote::capture(url, Path::new(destination));
    }
    let bin = locate()?;
    let mut cmd_args = vec!["fetch".to_owned(), url.clone(), destination.clone()];
    cmd_args.extend(rest.iter().cloned());
    let output = Command::new(&bin)
        .args(&cmd_args)
        .output()
        .map_err(|err| format!("Failed to run {}: {err}", bin.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            format!("palikoi-ingest fetch exited with status {}.", output.status)
        } else {
            msg.to_owned()
        });
    }
    super::verify(Path::new(destination))
}

#[cfg(target_os = "macos")]
pub(crate) fn preview_for_external(
    path: &Path,
    kind: &str,
    recipe: &Value,
) -> Result<Value, String> {
    let path_str = path.to_str().ok_or("Use a UTF-8 file path.")?.to_owned();
    let args = match kind {
        "xlsx" => {
            let first = recipe
                .get("first_row")
                .and_then(Value::u64)
                .unwrap_or(1)
                .to_string();
            let last = recipe
                .get("last_row")
                .and_then(Value::u64)
                .unwrap_or(40)
                .to_string();
            let mut a = vec!["xlsx".to_owned(), path_str, first, last];
            if let Some(Value::Array(sheets)) = recipe.get("sheets") {
                for s in sheets {
                    if let Some(name) = s.text() {
                        a.push(name.to_owned());
                    }
                }
            }
            a
        }
        "sqlite" | "geopackage" | "duckdb" => {
            let table = label(recipe, "table")?.to_owned();
            let limit = recipe
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(20)
                .to_string();
            vec![kind.to_owned(), path_str, table, limit]
        }
        "netcdf" => {
            let variable = label(recipe, "variable")?.to_owned();
            let limit = recipe
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(100)
                .to_string();
            vec!["netcdf".to_owned(), path_str, variable, limit]
        }
        "parquet" => {
            let limit = recipe
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(20)
                .to_string();
            vec!["parquet".to_owned(), path_str, limit]
        }
        "shapefile" => {
            let dbf = recipe
                .get("dbf_path")
                .and_then(Value::text)
                .map(str::to_owned)
                .unwrap_or_else(|| path.with_extension("dbf").to_string_lossy().into_owned());
            let prj = recipe
                .get("prj_path")
                .and_then(Value::text)
                .map(str::to_owned)
                .unwrap_or_else(|| path.with_extension("prj").to_string_lossy().into_owned());
            vec!["shapefile".to_owned(), path_str, dbf, prj]
        }
        _ => return Err(format!("Unsupported external preview kind {kind}.")),
    };
    extract(&args)
}

#[cfg(target_os = "macos")]
pub(crate) fn save_coverage_from_ui(
    path: &Path,
    destination: &Path,
    recipe: &Value,
) -> Result<Value, String> {
    let path_str = path.to_str().ok_or("Use a UTF-8 file path.")?.to_owned();
    let dest_str = destination
        .to_str()
        .ok_or("Use a UTF-8 destination path.")?
        .to_owned();
    let units = recipe
        .get("units")
        .and_then(Value::text)
        .unwrap_or("unitless")
        .to_owned();
    let datum = recipe
        .get("datum")
        .and_then(Value::text)
        .unwrap_or("WGS84")
        .to_owned();
    let mut args = vec!["coverage".to_owned(), path_str, dest_str, units, datum];
    if let Some(q) = recipe.get("quantity").and_then(Value::text)
        && !q.is_empty()
    {
        args.push(q.to_owned());
    }
    if let Some(band) = recipe.get("band").and_then(Value::u64) {
        args.push("--band".to_owned());
        args.push(band.to_string());
    }
    if let Some(reproj) = recipe.get("reproject").and_then(Value::text) {
        args.push("--reproject".to_owned());
        args.push(reproj.to_owned());
    }
    extract(&args)
}

#[cfg(target_os = "macos")]
pub(crate) fn default_external_recipe(kind: &str) -> Value {
    match kind {
        "xlsx" => Value::object([
            ("mode", "xlsx".into()),
            ("first_row", 1.0.into()),
            ("last_row", 40.0.into()),
            ("sheets", Value::Array(Vec::new())),
        ]),
        "sqlite" | "geopackage" | "duckdb" => Value::object([
            ("mode", kind.into()),
            ("table", "assays".into()),
            ("limit", 20.0.into()),
        ]),
        "netcdf" => Value::object([
            ("mode", "netcdf".into()),
            ("variable", "temperature".into()),
            ("limit", 100.0.into()),
        ]),
        "parquet" => Value::object([("mode", "parquet".into()), ("limit", 20.0.into())]),
        "shapefile" => Value::object([("mode", "shapefile".into())]),
        "coverage" => Value::object([
            ("mode", "coverage".into()),
            ("units", "m".into()),
            ("datum", "WGS84".into()),
            ("reproject", "bilinear".into()),
        ]),
        _ => Value::object([("mode", kind.into())]),
    }
}

pub(crate) fn mcp_extract_args(args: &Value) -> Result<Vec<String>, String> {
    let mode = label(args, "mode")?;
    let path = label(args, "path")?.to_owned();
    match mode {
        "xlsx" => {
            let first = args
                .get("first_row")
                .and_then(Value::u64)
                .ok_or("Provide first_row for xlsx extraction.")?
                .to_string();
            let last = args
                .get("last_row")
                .and_then(Value::u64)
                .ok_or("Provide last_row for xlsx extraction.")?
                .to_string();
            let mut out = vec!["xlsx".into(), path, first, last];
            if let Some(Value::Array(sheets)) = args.get("sheets") {
                for s in sheets {
                    if let Some(name) = s.text() {
                        out.push(name.to_owned());
                    }
                }
            }
            Ok(out)
        }
        "sqlite" | "geopackage" | "duckdb" => {
            let table = label(args, "table")?.to_owned();
            let limit = args
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(500)
                .to_string();
            Ok(vec![mode.into(), path, table, limit])
        }
        "sql" => {
            let mut out = vec!["sql".into(), path];
            if let Some(target) = args.get("target").and_then(Value::text) {
                out.push(target.to_owned());
            } else if let Some(env_var) = args.get("connection_env").and_then(Value::text) {
                out.push(env_var.to_owned());
            }
            Ok(out)
        }
        "netcdf" => {
            let variable = label(args, "variable")?.to_owned();
            let limit = args
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(1000)
                .to_string();
            Ok(vec!["netcdf".into(), path, variable, limit])
        }
        "parquet" => {
            let limit = args
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(500)
                .to_string();
            Ok(vec!["parquet".into(), path, limit])
        }
        "shapefile" => {
            let dbf = label(args, "dbf_path")?.to_owned();
            let prj = label(args, "prj_path")?.to_owned();
            Ok(vec!["shapefile".into(), path, dbf, prj])
        }
        "postgresql" => {
            let mut out = vec!["postgresql".into(), path];
            if let Some(env_var) = args.get("connection_env").and_then(Value::text) {
                out.push(env_var.to_owned());
            }
            Ok(out)
        }
        "miniseed" | "sac" => {
            let limit = args
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(5000)
                .to_string();
            Ok(vec![mode.into(), path, limit])
        }
        "segy" => {
            let traces = args
                .get("trace_limit")
                .and_then(Value::u64)
                .unwrap_or(100)
                .to_string();
            let samples = args
                .get("limit")
                .and_then(Value::u64)
                .unwrap_or(5000)
                .to_string();
            Ok(vec!["segy".into(), path, traces, samples])
        }
        "coverage" => {
            let destination = label(args, "destination")?.to_owned();
            let units = label(args, "units")?.to_owned();
            let datum = label(args, "datum")?.to_owned();
            let mut out = vec!["coverage".into(), path, destination, units, datum];
            if let Some(q) = args.get("quantity").and_then(Value::text) {
                out.push(q.to_owned());
            }
            if let Some(b) = args.get("band").and_then(Value::u64) {
                out.push("--band".into());
                out.push(b.to_string());
            }
            if let Some(r) = args.get("reproject").and_then(Value::text) {
                out.push("--reproject".into());
                out.push(r.to_owned());
            }
            Ok(out)
        }
        _ => Err(format!("Unsupported extract_external_data mode {mode}.")),
    }
}
