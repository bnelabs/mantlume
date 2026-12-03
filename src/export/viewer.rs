//! One-file offline viewer with an embedded and checkable scientific record.

use crate::{
    experiment::label,
    json::{self, Value},
    packs::{Pack, read_at_most, sha256_hex},
    project,
};
use std::{io::Write, path::Path};

pub(crate) fn save(
    input: &Path,
    destination: &Path,
    installed: impl FnOnce() -> Result<Vec<Pack>, String>,
) -> Result<(), String> {
    let bytes = read_at_most(input, 64 * 1024 * 1024)?;
    let utf8 = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
    let saved = json::parse(utf8.trim_start_matches('\u{feff}'))?;
    let format = label(&saved, "format")?;
    let mut map = Value::Null;
    let mut charts = Value::Array(Vec::new());
    let (document, verification) = match format {
        crate::qa::FORMAT => {
            if saved.get("diagnostics").is_some() {
                charts = Value::Array(
                    crate::qa::plot_files(&saved)?
                        .into_iter()
                        .map(|(name, svg)| {
                            Value::object([
                                ("name", name.into()),
                                ("sha256", sha256_hex(svg.as_bytes()).into()),
                                ("svg", svg.into()),
                            ])
                        })
                        .collect(),
                );
            }
            (saved, "Archived quality report")
        }
        crate::geochronology::SUMMARY
        | crate::geochronology::COMPARE
        | crate::geochronology::CONCORDIA
        | crate::geochronology::LUHF => (
            crate::geochronology::replay(&saved)?,
            "Geochronology replay verified",
        ),
        _ => {
            let packs = installed()?;
            let packs = packs.iter().collect::<Vec<_>>();
            if matches!(format, "mantlume-project/1" | "mantlume-project/2") {
                let project = project::reopen(&saved, &packs)?;
                map = crate::project::paper_evidence::viewer_map(&project, &packs)?;
                (project, "Project replay verified")
            } else {
                let study = project::study::replay(&saved, &packs)?;
                if let Some(project) = study.get("original_project") {
                    map = crate::project::paper_evidence::viewer_map(project, &packs)?;
                }
                (study, "Study or analysis replay verified")
            }
        }
    };
    let document = document.encode();
    let map = map.encode();
    let envelope = Value::object([
        ("format", "palikoi-offline-viewer/1".into()),
        ("verification", verification.into()),
        ("source_sha256", sha256_hex(&bytes).into()),
        ("archive_sha256", sha256_hex(document.as_bytes()).into()),
        ("record", document.into()),
        ("map_sha256", sha256_hex(map.as_bytes()).into()),
        ("map", map.into()),
        ("quality_charts", charts),
    ]);
    // The browser reads the canonical JSON string before interpreting the
    // scientific record. Escaping HTML delimiters keeps the script inert.
    let envelope = envelope
        .encode()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    let (before, after) = include_str!("viewer.html")
        .split_once("PALIKOI_ARCHIVE_JSON")
        .ok_or("Missing viewer archive slot.")?;
    crate::export::atomic_create(destination, |file| {
        file.write_all(before.as_bytes())?;
        file.write_all(envelope.as_bytes())?;
        file.write_all(after.as_bytes())
    })
    .map_err(|error| format!("Save offline viewer at {}: {error}", destination.display()))
}
