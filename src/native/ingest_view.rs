//! Review local bytes and normalized fields before writing an offline source pack.

use super::{
    APP, chart_view,
    dialogs::{experiment_notice, panel_path},
    ffi::{
        NIL, Obj, Rect, Sel, allocation, class, register, release, rust_string, selector, send,
        string,
    },
};
use crate::{
    experiment::{field, label},
    ingest,
    json::{self, Value},
    project::study::rows,
};
use std::{
    fmt::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum Kind {
    Table,
    Geography(&'static str),
    Crystal,
    External(&'static str),
}

fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "csv" | "tsv" | "txt" | "dat" => Some(Kind::Table),
        "geojson" => Some(Kind::Geography("geojson")),
        "gml" => Some(Kind::Geography("gml")),
        "gpx" => Some(Kind::Geography("gpx")),
        "kml" => Some(Kind::Geography("kml")),
        "las" => Some(Kind::Geography("las")),
        "cif" => Some(Kind::Crystal),
        "xlsx" => Some(Kind::External("xlsx")),
        "sqlite" | "db" => Some(Kind::External("sqlite")),
        "gpkg" => Some(Kind::External("geopackage")),
        "duckdb" => Some(Kind::External("duckdb")),
        "shp" => Some(Kind::External("shapefile")),
        "nc" | "nc4" | "h5" | "hdf5" => Some(Kind::External("netcdf")),
        "parquet" => Some(Kind::External("parquet")),
        "tif" | "tiff" => Some(Kind::External("coverage")),
        _ => None,
    }
}

pub(super) fn is_import_source(path: &Path) -> bool {
    kind(path).is_some()
}

struct Reviewed {
    value: Value,
    source_sha256: String,
    recipe: Option<Value>,
}

impl Reviewed {
    fn load(path: &Path, kind: Kind, recipe: Option<Value>) -> Result<Self, String> {
        let value = match kind {
            Kind::Table => {
                ingest::preview(path, recipe.as_ref().ok_or("Supply a mapping recipe.")?, 20)?
            }
            Kind::Geography(format) => ingest::formats::preview(format, path)?,
            Kind::Crystal => ingest::preview_cif(path)?,
            Kind::External("coverage") => {
                let bytes = crate::packs::read_at_most(path, ingest::remote::MAX_CAPTURE_BYTES)?;
                Value::object([
                    ("source_format", "GeoTIFF coverage".into()),
                    ("source_sha256", crate::packs::sha256_hex(&bytes).into()),
                    (
                        "note",
                        "Edit units, datum, optional band, and reprojection (bilinear/nearest), then click Save offline pack… to normalize with palikoi-ingest."
                            .into(),
                    ),
                ])
            }
            Kind::External(mode) => {
                let params = recipe.as_ref().ok_or("Supply extraction parameters.")?;
                match ingest::companion::preview_for_external(path, mode, params) {
                    Ok(extracted) => extracted,
                    Err(err) => {
                        let bytes = crate::packs::read_at_most(path, 40_000_000)?;
                        Value::object([
                            ("source_format", mode.into()),
                            ("source_sha256", crate::packs::sha256_hex(&bytes).into()),
                            ("preview_error", err.into()),
                        ])
                    }
                }
            }
        };
        let source_sha256 = label(&value, "source_sha256")?.into();
        Ok(Self {
            value,
            source_sha256,
            recipe,
        })
    }

    fn positions(&self) -> Vec<(f64, f64, String)> {
        if self.recipe.is_none() {
            return rows(&self.value, "sample_positions")
                .iter()
                .filter_map(|r| {
                    Some((
                        r.get("longitude")?.number()?,
                        r.get("latitude")?.number()?,
                        format!("Source row {}", r.get("source_row")?.encode()),
                    ))
                })
                .collect();
        }
        let column = |role| {
            rows(&self.value, "columns")
                .iter()
                .find(|c| c.get("role").and_then(Value::text) == Some(role))
                .and_then(|item| item.get("key"))
                .and_then(Value::text)
        };
        let (Some(longitude), Some(latitude)) = (column("longitude"), column("latitude")) else {
            return Vec::new();
        };
        rows(&self.value, "records")
            .iter()
            .filter_map(|r| {
                let cells = r.get("cells")?;
                let x = cells.get(longitude)?.get("value")?.number()?;
                let y = cells.get(latitude)?.get("value")?.number()?;
                Some((
                    x,
                    y,
                    format!("Source row {}", r.get("source_row")?.encode()),
                ))
            })
            .collect()
    }

    fn text(&self) -> String {
        let value = &self.value;
        if let Some(err) = value.get("preview_error").and_then(Value::text) {
            return format!(
                "External source preview pending parameter update:\n\n{err}\n\nUpdate the parameters on the left and click Refresh preview."
            );
        }
        if value.get("format").and_then(Value::text) == Some("palikoi-external-data-extract/1") {
            return format!(
                "External extraction preview ({})\nSHA-256: {}\n\n{}",
                value
                    .get("algorithm")
                    .and_then(Value::text)
                    .unwrap_or("unknown"),
                self.source_sha256,
                value
                    .get("data")
                    .map_or_else(String::new, Value::encode_pretty),
            );
        }
        if let Some(note) = value.get("note").and_then(Value::text) {
            return format!("{note}\n\nSHA-256: {}", self.source_sha256);
        }
        if self.recipe.is_none() {
            let mut out = String::new();
            if let Some(crs) = value.get("source_crs").and_then(Value::text) {
                let _ = writeln!(out, "Coordinate reference  {crs}\n");
                if let Some(features) = value.get("features") {
                    let _ = writeln!(out, "Feature counts\n{}\n", features.encode_pretty());
                }
                if let Some(curves) = value
                    .get("log_summary")
                    .filter(|value| **value != Value::Null)
                {
                    let _ = writeln!(out, "Log fields and units\n{}\n", curves.encode_pretty());
                }
                let positions = self.positions();
                let _ = writeln!(out, "{} coordinates in the map preview", positions.len());
                for (lon, lat, record) in positions.into_iter().take(12) {
                    let _ = writeln!(out, "{record}   {lat:.6}°   {lon:.6}°");
                }
            } else if let Some(cell) = value.get("cell") {
                let _ = writeln!(
                    out,
                    "CIF unit cell · crystallographic coordinates\n\n{}",
                    cell.encode_pretty()
                );
            }
            return out;
        }
        let mut out = format!(
            "Showing {} of {} rows\n\n",
            rows(value, "records").len(),
            value
                .get("total_records")
                .map_or(String::new(), Value::encode)
        );
        let columns = rows(value, "columns");
        for column in columns {
            let key = column.get("key").and_then(Value::text).unwrap_or_default();
            let unit = column
                .get("source_unit")
                .and_then(Value::text)
                .map_or(String::new(), |u| format!(" ({u})"));
            let _ = writeln!(out, "{key}{unit}");
        }
        out.push('\n');
        for row in rows(value, "records") {
            let index = row.get("source_row").and_then(Value::number).unwrap_or(0.);
            let _ = write!(out, "Row {index:.0}");
            if let Some(cells) = row.get("cells") {
                for column in columns {
                    let key = column.get("key").and_then(Value::text).unwrap_or_default();
                    let Some(cell) = cells.get(key) else { continue };
                    let raw = cell
                        .get("raw")
                        .and_then(Value::text)
                        .unwrap_or_default()
                        .replace(['\n', '\r'], " ");
                    let status = cell.get("status").and_then(Value::text).unwrap_or_default();
                    let annotation = match status {
                        "censored_below_lod" => " (below LOD)",
                        "missing" => " (missing)",
                        "invalid" => " (invalid)",
                        _ => "",
                    };
                    let _ = write!(out, "   {key}  {raw}{annotation}");
                }
            }
            out.push('\n');
        }
        out
    }
}

pub(super) struct Panel {
    window: Obj,
    target: Obj,
    editor: Obj,
    summary: Obj,
    status: Obj,
    map_button: Obj,
    save_button: Obj,
    source: Option<(PathBuf, Kind, Reviewed)>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn notify(message: &str) {
    let controls = APP.with(|app| {
        app.ingest_view
            .try_borrow()
            .ok()?
            .as_ref()
            .map(|panel| panel.status)
    });
    if let Some(label) = controls {
        unsafe {
            send!(label,"setStringValue:"=>(),string(message)=>Obj);
        }
    }
}

fn update_summary() {
    let display = APP.with(|app| {
        let state = app.ingest_view.try_borrow().ok()?;
        let panel = state.as_ref()?;
        let (path, _, review) = panel.source.as_ref()?;
        Some((
            panel.summary,
            panel.status,
            panel.map_button,
            panel.save_button,
            review.text(),
            review.positions().len(),
            format!(
                "{} · Reviewed source SHA-256 {}",
                path.file_name().unwrap_or_default().to_string_lossy(),
                &review.source_sha256[..12]
            ),
        ))
    });
    if let Some((summary, status, map, save, contents, points, message)) = display {
        unsafe {
            send!(summary,"setString:"=>(),string(&contents)=>Obj);
            send!(status,"setStringValue:"=>(),string(&message)=>Obj);
            send!(map,"setEnabled:"=>(),points>0=>bool);
            send!(save,"setEnabled:"=>(),true=>bool);
        }
    }
}

pub(super) fn open_path(path: &Path) -> Result<(), String> {
    let kind = kind(path).ok_or(
        "Choose a CSV, TSV, GeoJSON, GML, GPX, KML, LAS, CIF, GeoTIFF, NetCDF/HDF5, Parquet, DuckDB, SQLite, GeoPackage, Shapefile or XLSX file.",
    )?;
    let recipe = match kind {
        Kind::Table => Some(field(&ingest::sniff(path)?, "recipe")?.clone()),
        Kind::External(mode) => Some(ingest::companion::default_external_recipe(mode)),
        _ => None,
    };
    let reviewed = Reviewed::load(path, kind, recipe)?;
    let mapping = reviewed
        .recipe
        .as_ref()
        .map_or(String::new(), Value::encode_pretty);
    if !APP.with(|app| app.ingest_view.borrow().is_some()) {
        let panel = Panel::new();
        APP.with(|app| app.ingest_view.replace(Some(panel)));
    }
    let (window, editor) = APP.with(|app| {
        let mut panels = app.ingest_view.borrow_mut();
        let panel = panels.as_mut().expect("opened import inspector");
        panel.source = Some((path.to_owned(), kind, reviewed));
        (panel.window, panel.editor)
    });
    unsafe {
        send!(editor,"setEditable:"=>(),matches!(kind,Kind::Table|Kind::External(_))=>bool);
        send!(editor,"setString:"=>(),string(&mapping)=>Obj);
        send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
    }
    update_summary();
    Ok(())
}

pub(super) fn open() {
    let picker = unsafe {
        let panel = send!(class(c"NSOpenPanel"),"openPanel"=>Obj);
        send!(panel,"setTitle:"=>(),string("Preview a data source")=>Obj);
        send!(panel,"setPrompt:"=>(),string("Preview")=>Obj);
        send!(panel,"setMessage:"=>(),string("Choose a CSV, TSV, GeoJSON, LAS, CIF, GeoTIFF, NetCDF/HDF5, Parquet, DuckDB, SQLite, Shapefile or XLSX file.")=>Obj);
        panel
    };
    if let Some(path) = panel_path(picker)
        && let Err(error) = open_path(&path)
    {
        experiment_notice("Source preview", &error);
    }
}

fn edited_source() -> Option<(PathBuf, Kind, Option<Value>, Obj)> {
    APP.with(|app| {
        let current = app.ingest_view.try_borrow().ok()?;
        let panel = current.as_ref()?;
        let (path, kind, review) = panel.source.as_ref()?;
        Some((path.clone(), *kind, review.recipe.clone(), panel.editor))
    })
}

fn edited_recipe(editor: Obj, initial: Option<&Value>) -> Result<Option<Value>, String> {
    initial
        .map(|_| json::parse(&unsafe { rust_string(send!(editor,"string"=>Obj)) }))
        .transpose()
}

fn refresh() -> Result<(), String> {
    let Some((path, kind, initial, editor)) = edited_source() else {
        return Ok(());
    };
    let reviewed = Reviewed::load(&path, kind, edited_recipe(editor, initial.as_ref())?)?;
    APP.with(|app| {
        if let Some(panel) = app.ingest_view.borrow_mut().as_mut() {
            panel.source = Some((path, kind, reviewed));
        }
    });
    update_summary();
    Ok(())
}

fn save() -> Result<(), String> {
    let Some((path, kind, initial, editor)) = edited_source() else {
        return Ok(());
    };
    if initial != edited_recipe(editor, initial.as_ref())? {
        return Err("Refresh the preview to review the edited mapping before saving.".into());
    }
    let pin = APP
        .with(|app| {
            app.ingest_view
                .borrow()
                .as_ref()?
                .source
                .as_ref()
                .map(|source| source.2.source_sha256.clone())
        })
        .ok_or("The preview is closed.")?;
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let picker = unsafe {
        let panel = send!(class(c"NSSavePanel"),"savePanel"=>Obj);
        send!(panel,"setNameFieldStringValue:"=>(),string(&format!("{title}-offline-pack"))=>Obj);
        send!(panel,"setPrompt:"=>(),string("Save pack")=>Obj);
        panel
    };
    if let Some(destination) = panel_path(picker) {
        match kind {
            Kind::Table => {
                ingest::create_pinned(
                    &path,
                    initial.as_ref().ok_or("Missing reviewed mapping.")?,
                    &destination,
                    Some(&pin),
                )?;
                ingest::verify(&destination)?;
            }
            Kind::Geography(format) => {
                ingest::formats::create_pinned(format, &path, &destination, Some(&pin))?;
                ingest::verify(&destination)?;
            }
            Kind::Crystal => {
                ingest::archive_cif(&path, &destination, &pin)?;
                ingest::verify(&destination)?;
            }
            Kind::External("coverage") => {
                let recipe = initial.as_ref().ok_or("Missing coverage parameters.")?;
                ingest::companion::save_coverage_from_ui(&path, &destination, recipe)?;
                ingest::verify(&destination)?;
            }
            Kind::External(mode) => {
                let recipe = initial.as_ref().ok_or("Missing extraction parameters.")?;
                let extracted = ingest::companion::preview_for_external(&path, mode, recipe)?;
                std::fs::create_dir(&destination)
                    .map_err(|err| format!("Create {}: {err}", destination.display()))?;
                crate::export::atomic_create(&destination.join("extract.json"), |file| {
                    use std::io::Write as _;
                    file.write_all(extracted.encode_pretty().as_bytes())
                })
                .map_err(|err| format!("Write extract.json: {err}"))?;
            }
        };
        notify(&format!(
            "Verified offline pack saved · {}",
            destination.display()
        ));
    }
    Ok(())
}

extern "C" fn button(_: Obj, _: Sel, sender: Obj) {
    let index = unsafe { send!(sender,"tag"=>isize) };
    let result = match index {
        0 => {
            open();
            Ok(())
        }
        1 => refresh(),
        2 => {
            let points = APP.with(|app| {
                app.ingest_view
                    .borrow()
                    .as_ref()?
                    .source
                    .as_ref()
                    .map(|source| source.2.positions())
            });
            points.map_or(Ok(()), chart_view::map_samples)
        }
        3 => save(),
        _ => Ok(()),
    };
    if let Err(error) = result {
        notify(&error);
    }
}

fn dropped(info: Obj) -> Option<PathBuf> {
    unsafe {
        let pasteboard = send!(info,"draggingPasteboard"=>Obj);
        let paths =
            send!(pasteboard,"propertyListForType:"=>Obj,string("NSFilenamesPboardType")=>Obj);
        let path = if !paths.is_null() && send!(paths,"count"=>usize) == 1 {
            rust_string(send!(paths,"objectAtIndex:"=>Obj,0usize=>usize))
        } else {
            let value = send!(pasteboard,"stringForType:"=>Obj,string("public.file-url")=>Obj);
            let url = send!(class(c"NSURL"),"URLWithString:"=>Obj,value=>Obj);
            if !send!(url,"isFileURL"=>bool) {
                return None;
            }
            rust_string(send!(url,"path"=>Obj))
        };
        let path = PathBuf::from(path);
        (path.is_file() && is_import_source(&path)).then_some(path)
    }
}

pub(super) extern "C" fn drag_enter(_: Obj, _: Sel, info: Obj) -> usize {
    usize::from(dropped(info).is_some())
}
pub(super) extern "C" fn drag_drop(_: Obj, _: Sel, info: Obj) -> bool {
    let Some(path) = dropped(info) else {
        return false;
    };
    match open_path(&path) {
        Ok(()) => true,
        Err(error) => {
            experiment_notice("Source preview", &error);
            false
        }
    }
}

pub(super) unsafe fn register_drop(view: Obj) {
    unsafe {
        let types = send!(class(c"NSMutableArray"),"array"=>Obj);
        send!(types,"addObject:"=>(),string("NSFilenamesPboardType")=>Obj);
        send!(types,"addObject:"=>(),string("public.file-url")=>Obj);
        send!(view,"registerForDraggedTypes:"=>(),types=>Obj);
    }
}

impl Panel {
    fn new() -> Self {
        let target_class = register(
            c"PalikoiIngestTarget",
            class(c"NSObject"),
            &[(selector("dispatch:\0"), button as *const (), c"v@:@")],
        );
        let view_class = register(
            c"PalikoiIngestContent",
            class(c"NSView"),
            &[
                (
                    selector("draggingEntered:\0"),
                    drag_enter as *const (),
                    c"Q@:@",
                ),
                (
                    selector("performDragOperation:\0"),
                    drag_drop as *const (),
                    c"B@:@",
                ),
            ],
        );
        unsafe {
            let target = send!(allocation(target_class),"init"=>Obj);
            let size = Rect::new(0., 0., 980., 600.);
            let window = send!(allocation(class(c"NSWindow")),"initWithContentRect:styleMask:backing:defer:"=>Obj,
                size=>Rect,3usize=>usize,2usize=>usize,false=>bool);
            send!(window,"setTitle:"=>(),string("Data import preview")=>Obj);
            send!(window,"setReleasedWhenClosed:"=>(),false=>bool);
            let content = send!(allocation(view_class),"initWithFrame:"=>Obj,size=>Rect);
            register_drop(content);
            send!(window,"setContentView:"=>(),content=>Obj);
            release(content);
            let label = |name: &str, x: f64, y: f64, w: f64| {
                let field = send!(class(c"NSTextField"),"labelWithString:"=>Obj,string(name)=>Obj);
                send!(field,"setFrame:"=>(),Rect::new(x,y,w,23.)=>Rect);
                send!(content,"addSubview:"=>(),field=>Obj);
                field
            };
            label("Mapping recipe", 22., 544., 387.);
            label("Normalized preview", 423., 544., 517.);
            let text = |name: &str, frame: Rect, editable: bool| {
                let scroll =
                    send!(allocation(class(c"NSScrollView")),"initWithFrame:"=>Obj,frame=>Rect);
                send!(scroll,"setHasVerticalScroller:"=>(),true=>bool);
                send!(scroll,"setBorderType:"=>(),2usize=>usize);
                let view = send!(allocation(class(c"NSTextView")),"initWithFrame:"=>Obj,Rect::new(0.,0.,frame.w(),frame.h())=>Rect);
                send!(view,"setRichText:"=>(),false=>bool);
                send!(view,"setEditable:"=>(),editable=>bool);
                send!(view,"setAccessibilityLabel:"=>(),string(name)=>Obj);
                send!(view,"setVerticallyResizable:"=>(),true=>bool);
                send!(view,"setAutoresizingMask:"=>(),2usize=>usize);
                let container = send!(view,"textContainer"=>Obj);
                send!(container,"setWidthTracksTextView:"=>(),true=>bool);
                let font = send!(class(c"NSFont"),"monospacedSystemFontOfSize:weight:"=>Obj,12f64=>f64,0f64=>f64);
                send!(view,"setFont:"=>(),font=>Obj);
                send!(scroll,"setDocumentView:"=>(),view=>Obj);
                release(view);
                send!(content,"addSubview:"=>(),scroll=>Obj);
                release(scroll);
                view
            };
            let editor = text(
                "Editable source mapping recipe",
                Rect::new(20., 95., 386., 443.),
                true,
            );
            let summary = text(
                "Preview rows and detected units",
                Rect::new(420., 95., 540., 443.),
                false,
            );
            let status = label("", 22., 60., 920.);
            let mut map_button = NIL;
            let mut save_button = NIL;
            for (index, name, x, w) in [
                (0, "Choose file…", 20., 124.),
                (1, "Refresh preview", 151., 143.),
                (2, "Map preview", 305., 135.),
                (3, "Save offline pack…", 776., 183.),
            ] {
                let item = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                   string(name)=>Obj,target=>Obj,selector("dispatch:\0")=>Sel);
                send!(item,"setTag:"=>(),index=>isize);
                send!(item,"setAccessibilityLabel:"=>(),string(name)=>Obj);
                send!(item,"setFrame:"=>(),Rect::new(x,16.,w,30.)=>Rect);
                send!(content,"addSubview:"=>(),item=>Obj);
                match index {
                    2 => map_button = item,
                    3 => save_button = item,
                    _ => {}
                }
            }
            send!(window,"center"=>());
            Self {
                window,
                target,
                editor,
                summary,
                status,
                map_button,
                save_button,
                source: None,
            }
        }
    }
}
