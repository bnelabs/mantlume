//! Offline source ingestion with byte-preserving, replayable mappings.

pub(crate) mod companion;
pub(crate) mod coords;
pub(crate) mod coverage;
mod erddap;
pub(crate) mod formats;
mod las;
pub(crate) mod remote;
mod tabular;
mod units;
mod xml;

use crate::{
    experiment::{self, field, label},
    json::{self, Value},
    packs::{read_at_most, sha256_hex},
};
use std::{fs, io::Write, path::Path};

pub(crate) const SOURCE_LIMIT: u64 = 16 * 1024 * 1024;
const RECEIPT_LIMIT: u64 = 128 * 1024 * 1024;
const PACK: &str = "palikoi-ingest-pack/1";
const SOURCE: &str = "source.bin";
const RECIPE: &str = "recipe.json";
const DATA: &str = "normalized.json";
const MANIFEST: &str = "manifest.json";

struct Source {
    bytes: Vec<u8>,
    http: Option<Value>,
}

fn read_source(path: &Path) -> Result<Source, String> {
    if !path.is_dir() {
        return Ok(Source {
            bytes: read_at_most(path, SOURCE_LIMIT)?,
            http: None,
        });
    }
    let manifest =
        experiment::read_json(&path.join(MANIFEST), 1_048_576, "HTTP response manifest")?;
    let bytes = read_at_most(&path.join(SOURCE), SOURCE_LIMIT)?;
    remote::verify_body(&manifest, &bytes)?;
    Ok(Source {
        bytes,
        http: Some(manifest),
    })
}

pub(crate) fn sniff(path: &Path) -> Result<Value, String> {
    let source = read_source(path)?;
    if erddap::recognizes(&source.bytes) {
        return erddap::sniff(&source.bytes);
    }
    tabular::sniff(&source.bytes)
}

pub(crate) fn preview(path: &Path, recipe: &Value, rows: usize) -> Result<Value, String> {
    let source = read_source(path)?;
    map_source(&source.bytes, recipe, Some(rows))
}

fn map_source(bytes: &[u8], recipe: &Value, rows: Option<usize>) -> Result<Value, String> {
    if !erddap::recognizes(bytes) {
        return tabular::map(bytes, recipe, rows);
    }
    let (projected, _) = erddap::project(bytes)?;
    let mut result = tabular::map_erddap(&projected, recipe, rows)?;
    if let Value::Object(fields) = &mut result {
        let csv_sha256 = fields
            .insert("source_sha256".into(), sha256_hex(bytes).into())
            .unwrap_or(Value::Null);
        fields.insert(
            "source_projection".into(),
            Value::object([
                ("algorithm", erddap::PROJECTION.into()),
                ("csv_sha256", csv_sha256),
            ]),
        );
    }
    Ok(result)
}

pub(crate) fn auto_map(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() as u64 > SOURCE_LIMIT {
        return Err("Use a source table of at most 16 MiB.".into());
    }
    let sniff = tabular::sniff(bytes)?;
    tabular::map(bytes, field(&sniff, "recipe")?, None)
}

pub(crate) fn create(path: &Path, recipe: &Value, destination: &Path) -> Result<Value, String> {
    create_pinned(path, recipe, destination, None)
}

pub(crate) fn create_pinned(
    path: &Path,
    recipe: &Value,
    destination: &Path,
    source_sha256: Option<&str>,
) -> Result<Value, String> {
    create_checked(path, recipe, destination, source_sha256, Ok)
}

pub(crate) fn create_checked(
    path: &Path,
    recipe: &Value,
    destination: &Path,
    source_sha256: Option<&str>,
    check: impl FnOnce(Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let source = read_source(path)?;
    verify_selected_bytes(&source.bytes, source_sha256)?;
    let data = map_source(&source.bytes, recipe, None)?.encode();
    let recipe_json = recipe.encode();
    let materials = [
        (SOURCE, source.bytes.as_slice()),
        (RECIPE, recipe_json.as_bytes()),
        (DATA, data.as_bytes()),
    ];
    let mut manifest = Value::object([
        ("format", PACK.into()),
        (
            "files_sha256",
            Value::object(materials.map(|(name, bytes)| (name, sha256_hex(bytes).into()))),
        ),
    ]);
    if let (Some(response), Value::Object(values)) = (source.http, &mut manifest) {
        values.insert("http_response".into(), response);
    }
    if data.len() as u64 > RECEIPT_LIMIT {
        return Err("Split the source into smaller tables before creating a pack.".into());
    }

    write_pack(destination, &manifest, materials, || {
        check(manifest.clone())
    })
}

pub(crate) fn verify(path: &Path) -> Result<Value, String> {
    let manifest = experiment::read_json(&path.join(MANIFEST), 1_048_576, "ingest manifest")?;
    match label(&manifest, "format")? {
        remote::FORMAT | remote::FORMAT_V2 => remote::verify(path, &manifest),
        "mantlume-atlas/1" => crate::packs::Pack::open(path)?.verify(),
        "palikoi-cif-source/1" => {
            let bytes = read_at_most(&path.join(SOURCE), SOURCE_LIMIT)?;
            verify_selected_bytes(&bytes, Some(label(&manifest, "source_sha256")?))?;
            let preview = cif_preview(&bytes)?;
            if field(&manifest, "preview")? != &preview {
                return Err("The saved CIF preview differs from the source replay.".into());
            }
            Ok(manifest)
        }
        _ => verified_data(path).map(|(manifest, _)| manifest),
    }
}

fn verify_selected_bytes(bytes: &[u8], expected: Option<&str>) -> Result<(), String> {
    if expected.is_some_and(|expected| sha256_hex(bytes) != expected) {
        return Err(
            "The source changed after preview. Review the current file before saving.".into(),
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn preview_cif(path: &Path) -> Result<Value, String> {
    cif_preview(&read_at_most(path, SOURCE_LIMIT)?)
}

fn cif_preview(bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Use a UTF-8 CIF source.")?;
    let cell = crate::crystal::xrd::preview(text.trim_start_matches('\u{feff}'))?;
    Ok(Value::object([
        ("source_format", "CIF".into()),
        ("source_sha256", sha256_hex(bytes).into()),
        ("cell", cell),
    ]))
}

#[cfg(target_os = "macos")]
pub(crate) fn archive_cif(
    path: &Path,
    destination: &Path,
    expected: &str,
) -> Result<Value, String> {
    let bytes = read_at_most(path, SOURCE_LIMIT)?;
    verify_selected_bytes(&bytes, Some(expected))?;
    let manifest = Value::object([
        ("format", "palikoi-cif-source/1".into()),
        ("source_file", SOURCE.into()),
        ("source_sha256", expected.into()),
        ("preview", cif_preview(&bytes)?),
    ]);
    write_pack(destination, &manifest, [(SOURCE, bytes.as_slice())], || {
        Ok(manifest.clone())
    })
}

pub(crate) fn verified_data(path: &Path) -> Result<(Value, Value), String> {
    let manifest = experiment::read_json(&path.join(MANIFEST), 1_048_576, "ingest manifest")?;
    if label(&manifest, "format")? != PACK {
        return Err(format!("Open a {PACK} directory."));
    }
    let pins = field(&manifest, "files_sha256")?;
    experiment::fields(pins, "ingest file pins", &[SOURCE, RECIPE, DATA])?;
    let read = |name, limit| -> Result<Vec<u8>, String> {
        let bytes = read_at_most(&path.join(name), limit)?;
        if sha256_hex(&bytes) != label(pins, name)? {
            return Err(format!(
                "Ingest pack file {name} differs from its SHA-256 pin."
            ));
        }
        Ok(bytes)
    };
    let raw = read(SOURCE, SOURCE_LIMIT)?;
    if let Some(response) = manifest.get("http_response") {
        remote::verify_body(response, &raw)?;
    }
    let recipe = read(RECIPE, SOURCE_LIMIT)?;
    let data = read(DATA, RECEIPT_LIMIT)?;
    let recipe_text = std::str::from_utf8(&recipe).map_err(|e| e.to_string())?;
    let replay = map_source(&raw, &json::parse(recipe_text)?, None)?;
    if replay.encode().as_bytes() != data {
        return Err(
            "Normalized records differ from the replay of the pinned source and recipe.".into(),
        );
    }
    Ok((manifest, replay))
}

fn write_pack<'a>(
    destination: &Path,
    manifest: &Value,
    materials: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    verify: impl FnOnce() -> Result<Value, String>,
) -> Result<Value, String> {
    fs::create_dir(destination).map_err(|error| {
        format!(
            "Create new ingest pack at {}: {error}",
            destination.display()
        )
    })?;
    let mut created = Vec::new();
    let result = (|| {
        let mut write = |name: &str, bytes: &[u8]| -> Result<(), String> {
            let path = destination.join(name);
            crate::export::atomic_create(&path, |file| file.write_all(bytes))
                .map_err(|error| format!("{}: {error}", path.display()))?;
            created.push(path);
            Ok(())
        };
        for (name, bytes) in materials {
            write(name, bytes)?;
        }
        write(MANIFEST, manifest.encode().as_bytes())?;
        verify()
    })();
    if result.is_err() {
        for path in created.into_iter().rev() {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(destination);
    }
    result
}
