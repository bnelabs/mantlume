//! Explicit HTTP response capture and verification.
//! Supports single-page (`palikoi-ingest-response/1`) and paginated (`palikoi-ingest-response/2`)
//! response packs up to 256 MiB.

use super::SOURCE;
use crate::{
    experiment::{field, label, list},
    json::Value,
    packs::{read_at_most, sha256, sha256_hex},
};
use std::path::Path;

pub(super) const FORMAT: &str = "palikoi-ingest-response/1";
pub(super) const FORMAT_V2: &str = "palikoi-ingest-response/2";
pub(crate) const MAX_CAPTURE_BYTES: u64 = 256 * 1024 * 1024;

#[cfg(target_os = "macos")]
pub(crate) fn capture(url: &str, destination: &Path) -> Result<Value, String> {
    if !url.starts_with("https://") || url.len() > 8192 || url.chars().any(char::is_control) {
        return Err("Enter a valid HTTPS URL of at most 8192 bytes.".into());
    }
    let response = crate::native::http::capture(url, super::SOURCE_LIMIT as usize)?;
    let manifest = Value::object([
        ("format", FORMAT.into()),
        ("algorithm", "foundation-http-get/v1".into()),
        ("request_url", url.into()),
        ("response_url", response.final_url.into()),
        ("status", (response.status as f64).into()),
        (
            "headers",
            Value::Object(
                response
                    .headers
                    .into_iter()
                    .map(|(name, value)| (name, value.into()))
                    .collect(),
            ),
        ),
        ("body_file", SOURCE.into()),
        ("body_bytes", (response.bytes.len() as f64).into()),
        ("body_sha256", sha256_hex(&response.bytes).into()),
    ]);
    super::write_pack(
        destination,
        &manifest,
        [(SOURCE, response.bytes.as_slice())],
        || Ok(manifest.clone()),
    )
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn capture(_url: &str, _destination: &Path) -> Result<Value, String> {
    Err(
        "HTTPS response capture on this platform requires the palikoi-ingest companion binary."
            .into(),
    )
}

pub(super) fn verify(path: &Path, manifest: &Value) -> Result<Value, String> {
    match label(manifest, "format")? {
        FORMAT => {
            verify_body(
                manifest,
                &read_at_most(&path.join(SOURCE), MAX_CAPTURE_BYTES)?,
            )?;
            Ok(manifest.clone())
        }
        FORMAT_V2 => verify_v2(path, manifest),
        other => Err(format!("Unsupported remote response format {other}.")),
    }
}

pub(super) fn verify_body(manifest: &Value, body: &[u8]) -> Result<(), String> {
    if label(manifest, "format")? != FORMAT
        || label(manifest, "body_file")? != SOURCE
        || label(manifest, "body_sha256")? != sha256_hex(body)
        || manifest.get("body_bytes").and_then(Value::u64) != Some(body.len() as u64)
    {
        return Err("The saved response differs from its SHA-256 pin.".into());
    }
    Ok(())
}

fn verify_v2(path: &Path, manifest: &Value) -> Result<Value, String> {
    let pages = list(field(manifest, "pages")?, "pages", 1, 1000)?;
    let expected_count = manifest
        .get("page_count")
        .and_then(Value::u64)
        .ok_or("Missing page_count in paginated response manifest.")?;
    if expected_count != pages.len() as u64 {
        return Err("Paginated response page_count differs from pages array length.".into());
    }
    let expected_total = manifest
        .get("total_bytes")
        .and_then(Value::u64)
        .ok_or("Missing total_bytes in paginated response manifest.")?;
    let expected_combined = label(manifest, "combined_sha256")?;

    let mut total_bytes = 0u64;
    let mut hasher = sha256::Hasher::new();
    for page in pages {
        let file = label(page, "body_file")?;
        if file.contains('/') || file.contains('\\') || file.contains("..") {
            return Err("Invalid page filename in paginated response manifest.".into());
        }
        let body = read_at_most(&path.join(file), MAX_CAPTURE_BYTES)?;
        let len = body.len() as u64;
        if page.get("body_bytes").and_then(Value::u64) != Some(len)
            || label(page, "body_sha256")? != sha256_hex(&body)
        {
            return Err(format!(
                "Saved response page {file} differs from its SHA-256 pin."
            ));
        }
        total_bytes = total_bytes
            .checked_add(len)
            .filter(|&sum| sum <= MAX_CAPTURE_BYTES)
            .ok_or("Paginated response exceeds 256 MiB limit.")?;
        hasher.update(&body);
    }
    if total_bytes != expected_total {
        return Err("Paginated response total_bytes differs from saved page sizes.".into());
    }
    if hasher.finish_hex() != expected_combined {
        return Err("Paginated response combined_sha256 differs from saved pages.".into());
    }
    Ok(manifest.clone())
}
