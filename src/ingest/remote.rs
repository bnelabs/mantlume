//! Explicit HTTP response capture. The saved body is the offline ingest input.

use super::{SOURCE, SOURCE_LIMIT};
use crate::{
    experiment::label,
    json::Value,
    packs::{read_at_most, sha256_hex},
};
use std::path::Path;

pub(super) const FORMAT: &str = "palikoi-ingest-response/1";

#[cfg(target_os = "macos")]
pub(crate) fn capture(url: &str, destination: &Path) -> Result<Value, String> {
    if !url.starts_with("https://") || url.len() > 8192 || url.chars().any(char::is_control) {
        return Err("Enter a valid HTTPS URL of at most 8192 bytes.".into());
    }
    let response = crate::native::http::capture(url, SOURCE_LIMIT as usize)?;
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
    Err("HTTPS response capture uses macOS Foundation. Download the response bytes and ingest the saved file on this host.".into())
}

pub(super) fn verify(path: &Path, manifest: &Value) -> Result<Value, String> {
    verify_body(manifest, &read_at_most(&path.join(SOURCE), SOURCE_LIMIT)?)?;
    Ok(manifest.clone())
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
