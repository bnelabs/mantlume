use super::atlas_controller::install_atlas_pack;
use super::dialogs::{choose, experiment_notice, panel_path};
use super::ffi::{Obj, Pool, class, decode, send, string};
use super::simulation_controller::review_project;
use super::{Mode, Selection, Theme, study_view, with_state};
use crate::data;
use crate::export::{self, Format};
use crate::geochronology;
use crate::json::Value;
use crate::packs::Pack;
use crate::project::study;
use crate::stratigraphy::{age_depth, backstrip};

pub(super) fn import() {
    let _pool = Pool::new();
    let panel = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Import data") => Obj);
        send!(panel, "setMessage:" => (), string("Choose a saved project, scientific receipt, atlas pack, data file, or north-up image.") => Obj);
        send!(panel, "setCanChooseDirectories:" => (), true => bool);
        panel
    };
    let Some(path) = panel_path(panel) else {
        return;
    };
    let extension = path
        .extension()
        .and_then(|a| a.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let body = with_state(|s| s.body);
    if path.is_dir() || path.file_name().is_some_and(|name| name == "manifest.json") {
        if let Err(error) = Pack::open(&path).and_then(|pack| install_atlas_pack(pack, None)) {
            experiment_notice("Open atlas pack", &error);
        }
    } else if extension == "json" {
        let result = crate::project::read(&path).and_then(|saved| {
            with_state(|state| {
                let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                match saved.get("format").and_then(Value::text) {
                    Some(crate::qa::FORMAT) => Ok(saved),
                    Some(
                        study::RECEIPT
                        | study::LEGACY_RECEIPT
                        | study::OBSERVATIONS
                        | study::OBSERVATIONS_V1
                        | study::LEGACY_OBSERVATIONS
                        | study::ANALYSIS,
                    ) => study::replay(&saved, &installed),
                    Some(
                        geochronology::COMPARE
                        | geochronology::LUHF
                        | geochronology::SUMMARY
                        | geochronology::CONCORDIA,
                    ) => geochronology::replay(&saved),
                    Some(format) if super::chart_view::supports(format) => {
                        study::replay(&saved, &installed)
                    }
                    Some(age_depth::FORMAT) => {
                        crate::research::replay_for_native_review(&saved, &installed)?
                            .ok_or_else(|| "Missing stratigraphic analysis.".into())
                    }
                    _ => crate::project::reopen(&saved, &installed),
                }
            })
        });
        match result {
            Ok(document) => {
                let format = document.get("format").and_then(Value::text);
                let analysis = if format == Some(study::ANALYSIS) {
                    document.get("result").unwrap_or(&document)
                } else {
                    &document
                };
                match analysis.get("format").and_then(Value::text) {
                    Some(crate::qa::FORMAT) => {
                        if let Err(error) = super::quality_view::review(analysis) {
                            experiment_notice("Data quality", &error);
                        }
                        return;
                    }
                    Some(format)
                        if super::chart_view::supports(format) && format != study::COMPARISON =>
                    {
                        if let Err(error) = super::chart_view::review(analysis) {
                            experiment_notice("Scientific charts", &error);
                        }
                        return;
                    }
                    Some(age_depth::FORMAT | backstrip::FORMAT) => {
                        if let Err(error) = super::basin_view::review(analysis) {
                            experiment_notice("Stratigraphic analysis", &error);
                        }
                        return;
                    }
                    Some(geochronology::COMPARE | geochronology::LUHF) => {
                        if let Err(error) = super::geochronology_view::review(analysis) {
                            experiment_notice("Geochronology", &error);
                        }
                        return;
                    }
                    Some(geochronology::SUMMARY | geochronology::CONCORDIA) => {
                        super::geochronology_view::summary(analysis);
                        return;
                    }
                    Some(
                        crate::structural::FABRIC_FORMAT | crate::structural::PALEOSTRESS_FORMAT,
                    ) => {
                        if let Err(error) = super::structural_view::review(analysis) {
                            experiment_notice("Structural fabric & stereonet", &error);
                        }
                        return;
                    }
                    _ => {}
                }
                if matches!(
                    document.get("format").and_then(Value::text),
                    Some(study::OBSERVATIONS | study::OBSERVATIONS_V1 | study::LEGACY_OBSERVATIONS)
                ) {
                    if let Err(error) =
                        with_state(|state| study_view::restore_observations(state, &document))
                    {
                        experiment_notice("Open study observations", &error);
                    }
                    return;
                }
                if let Some(project) = document.get("original_project") {
                    let result = review_project(project, false);
                    match result {
                        Ok(()) => {
                            if format == Some(study::COMPARISON) {
                                let _ = super::chart_view::review(&document);
                            }
                            with_state(|state| study_view::restore(state, document));
                        }
                        Err(error) => experiment_notice("Open study", &error),
                    }
                    return;
                }
                if let Err(error) = review_project(&document, false) {
                    experiment_notice("Open project", &error);
                }
            }
            Err(error) => experiment_notice("Open project", &error),
        }
    } else if extension == "csv" {
        let result = data::import_sites(&path);
        if result.is_err() && super::ingest_view::open_path(&path).is_ok() {
            return;
        }
        with_state(|state| match result {
            Ok(mut sites) => {
                for site in &mut sites {
                    site.body = body;
                }
                let start = state.all_sites().count();
                let length = sites.len();
                let lat = sites[0].latitude;
                let lon = sites[0].longitude;
                state.imports.extend(sites);
                state.selection = Selection::Site(start);
                state.center(lat, lon);
                state.mode = Mode::Atlas;
                state.status = format!(
                    "Imported {length} points · {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            Err(e) => state.status = e,
        });
    } else if super::ingest_view::is_import_source(&path) {
        if let Err(error) = super::ingest_view::open_path(&path) {
            experiment_notice("Source preview", &error);
        }
    } else if matches!(extension.as_str(), "png" | "tif" | "tiff" | "jpg" | "jpeg") {
        let result = std::fs::metadata(&path)
            .map_err(|e| e.to_string())
            .and_then(|meta| {
                if meta.len() <= 40_000_000 {
                    Ok(())
                } else {
                    Err("Choose an image file up to 40 MB.".into())
                }
            })
            .and_then(|()| std::fs::read(&path).map_err(|e| e.to_string()))
            .and_then(|bytes| decode(&bytes))
            .and_then(|image| {
                if image.width == image.height * 2 {
                    Ok(image)
                } else {
                    Err("Use a 2:1 equirectangular image with −180° at its left edge.".into())
                }
            });
        with_state(|state| match result {
            Ok(image) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                state.custom.retain(|(b, _, _)| *b != body);
                state.custom.push((body, image, name));
                state.theme = Theme::User;
                state.atlas_cache = None;
                state.mode = Mode::Atlas;
                state.status = "Image attached to current session.".into();
            }
            Err(e) => state.status = e,
        });
    } else {
        with_state(|s| {
            s.status =
                "Choose a project JSON, extracted pack, sample CSV, PNG, JPEG or TIFF.".into()
        });
    }
}

pub(super) fn export() {
    let _pool = Pool::new();
    let formats = [
        ("CSV · results table", Format::Csv),
        ("Excel · results and model inputs", Format::Xlsx),
        ("PDF · reaction report", Format::Pdf),
        ("JSON · replayable run", Format::Json),
        ("AVI · reaction chart video", Format::Avi),
        ("OBJ · calcite unit cell", Format::Obj),
    ];
    let labels = formats
        .iter()
        .map(|(label, _)| (*label).into())
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Export scientific results",
        "Choose a format for the last completed run or the calcite unit cell.",
        &labels,
    ) else {
        return;
    };
    let format = formats[index].1;
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save Palikoi export") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(&format!("palikoi.{}", format.extension())) => Obj);
        panel
    };
    let Some(path) = panel_path(panel) else {
        return;
    };
    if Format::for_path(&path).ok() != Some(format) {
        with_state(|state| {
            state.status = format!(
                "Use the .{} extension for the chosen format.",
                format.extension()
            )
        });
        return;
    }
    let (run, crystal) = with_state(|state| (state.run.clone(), state.crystal.clone()));
    let result = export::save(&path, format, &run, &crystal);
    with_state(|state| {
        state.status = match result {
            Ok(()) => format!(
                "Saved {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => e.to_string(),
        }
    });
}
