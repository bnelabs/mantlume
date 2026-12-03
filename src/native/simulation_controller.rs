use super::dialogs::{alert, choose, experiment_notice, panel_path};
use super::ffi::{NIL, Obj, Pool, Rect, allocation, class, release, rust_string, send, string};
use super::{
    MappedStudy, Mode, Selection, diagram_view, metamorphic_view, paper_view, study_view,
    transect_view, with_state,
};
use crate::data::Body;
use crate::export;
use crate::json::Value;

pub(super) fn compare_experiment() {
    use crate::metapelite::coupled;
    use crate::{experiment, metabasite, metamorphic, petrology, sulfate, whole_rock};
    let _pool = Pool::new();
    let Some(choice) = choose(
        "Compare geochemical scenarios",
        "Choose an aqueous, igneous or metamorphic experiment. You can edit the inputs before running it.",
        &[
            "Buffered calcite".into(),
            "Sulfate mixing and mineral equilibrium".into(),
            "Apollo trace-element petrology".into(),
            "Glen Roy whole-rock reference grid".into(),
            "Metamorphic pressure–temperature path".into(),
            "Use current calcite water inputs".into(),
            "Whetstone Lake G2 · local bulk".into(),
            "Build a project from a mapped assay".into(),
            "Acebuches amphibolite equilibrium".into(),
            "Whetstone Lake burial and extraction".into(),
            "16LZWX2 garnet amphibolite · capsule benchmark".into(),
            "West Buchan · Kinnairdy–Maunderlea transect".into(),
            "Open an experiment JSON".into(),
        ],
    ) else {
        return;
    };
    let request = match choice {
        0 => crate::json::parse(experiment::EXAMPLE),
        1 => crate::json::parse(sulfate::EXAMPLE),
        2 => crate::json::parse(petrology::EXAMPLE),
        3 => crate::json::parse(whole_rock::EXAMPLE),
        4 => crate::json::parse(metamorphic::EXAMPLE),
        5 => crate::json::parse(experiment::EXAMPLE).map(|mut request| {
            let (inputs, source) = with_state(|state| {
                let input = state.run.input;
                let source = state
                    .selection_site()
                    .filter(|site| site.scenario == Some(input) && !site.source.is_empty())
                    .map_or_else(
                        || state.scenario_name.clone(),
                        |site| format!("{} · {}", site.name, site.source),
                    );
                (export::scenario_fields(input), source)
            });
            if let Value::Object(fields) = &mut request {
                fields.insert(
                    "water".into(),
                    Value::object([("inputs", inputs), ("source", source.into())]),
                );
            }
            request
        }),
        6 => crate::json::parse(include_str!("../../examples/whetstone-g2-made.json")),
        7 => {
            if let Err(error) = build_mapped_project() {
                experiment_notice("Mapped assay project", &error);
            }
            return;
        }
        8 => crate::json::parse(metabasite::EXAMPLE),
        9 | 11 => {
            let (input, title) = if choice == 9 {
                (
                    coupled::PROJECT_EXAMPLE,
                    "Whetstone Lake burial and extraction",
                )
            } else {
                (
                    include_str!("../../examples/buchan-kinnairdy-coupled-setup.json"),
                    "West Buchan transect",
                )
            };
            let project = crate::json::parse(input).and_then(|setup| {
                with_state(|state| {
                    let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                    crate::project::create(&setup, &installed)
                })
            });
            if let Err(error) = project.and_then(|document| review_project(&document, true)) {
                experiment_notice(title, &error);
            }
            return;
        }
        10 => crate::json::parse(metabasite::HELD_OUT_EXAMPLE),
        _ => {
            let panel = unsafe { send!(class(c"NSOpenPanel"), "openPanel" => Obj) };
            let Some(path) = panel_path(panel) else {
                return;
            };
            experiment::read_request(&path)
        }
    };
    let request = match request {
        Ok(request) => request,
        Err(err) => {
            experiment_notice("Open experiment", &err);
            return;
        }
    };
    edit_experiment(request);
}

fn build_mapped_project() -> Result<(), String> {
    use crate::experiment::{field, label};
    use crate::project;
    let Value::Array(assays) = with_state(|state| {
        project::assays(
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    })?
    else {
        return Err("The installed assay listing could not be read.".into());
    };
    let assays: Vec<_> = assays
        .iter()
        .filter_map(|item| {
            let assay = item.get("assay")?;
            let measurement = assay.get("measurements")?;
            (item.get("body")?.text()? == "Earth"
                && measurement.get("kind")?.text()? == "whole-rock-oxides")
                .then_some((item.get("selection")?, assay.get("sample_id")?.text()?))
        })
        .collect();
    if assays.is_empty() {
        return Err(
            "Import an Earth atlas pack with whole-rock assays and a bedrock survey pack.".into(),
        );
    }
    let names: Vec<_> = assays
        .iter()
        .map(|(selection, id)| {
            let pack = selection.get("pack").and_then(Value::text).unwrap_or("");
            format!("{id} · {pack}")
        })
        .collect();
    let Some(choice) = choose(
        "Select a measured assay",
        "The selected laboratory chemistry supplies the equilibrium model.",
        &names,
    ) else {
        return Ok(());
    };
    let (selection, sample_id) = assays[choice];
    let units = with_state(|state| {
        project::formations_for_assay(
            selection,
            Body::Earth,
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    })?;
    if units.is_empty() {
        return Err(format!(
            "Install a source geology pack with a polygon covering {sample_id}."
        ));
    }
    let names: Vec<_> = units.iter().map(|(name, _)| name.clone()).collect();
    let Some(unit) = choose(
        "Select the mapped unit",
        "These survey polygons contain the collection location.",
        &names,
    ) else {
        return Ok(());
    };
    let mut template = crate::json::parse(crate::metapelite::EXAMPLE)?;
    let Value::Object(values) = &mut template else {
        return Err("The embedded metapelite request is missing its inputs.".into());
    };
    for key in ["site", "formation", "bulk"] {
        values.remove(key);
    }
    values.insert(
        "conditions".into(),
        Value::object([
            ("h2o_g_per_100g_dry", 4.0.into()),
            (
                "source",
                "Illustrative retained water and Fe³⁺/ΣFe from the selected speciated assay."
                    .into(),
            ),
        ]),
    );
    if let Some(Value::Object(path)) = values.get_mut("path") {
        path.insert(
            "source".into(),
            "Illustrative P–T path for testing the selected chemistry.".into(),
        );
    }
    let setup = Value::object([
        ("format", project::SETUP_FORMAT.into()),
        (
            "title",
            format!("Mapped assay {}", label(selection, "sample_id")?).into(),
        ),
        ("body", "Earth".into()),
        ("assay", selection.clone()),
        ("formation", units[unit].1.clone()),
        ("experiment", template),
    ]);
    let document = with_state(|state| {
        project::create(
            &setup,
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    })?;
    field(&document, "simulation")?;
    review_project(&document, true)
}

pub(super) fn review_project(document: &Value, allow_save: bool) -> Result<(), String> {
    use crate::experiment::{field, label, locate};
    let setup = field(document, "setup")?;
    let body_name = label(setup, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(body_name))
        .ok_or("Unsupported project body.")?;
    let title = label(setup, "title")?;
    let assay = field(document, "assay")?;
    let site = locate(field(assay, "location")?)?;
    let assay_record = field(field(field(assay, "record")?, "attributes")?, "assay")?;
    let id = label(assay_record, "sample_id")?;
    let method = label(assay_record, "analysis_method")?;
    let uncertainty = label(field(assay_record, "uncertainty")?, "status")?;
    let formation = field(document, "formation")?;
    let formation_name = label(formation, "name")?;
    let layer = field(field(formation, "source")?, "layer")?;
    let scale = label(layer, "scale")?;
    let source = label(layer, "title")?;
    let units = label(field(assay_record, "measurements")?, "units")?;
    let simulation = field(document, "simulation")?;
    let request = field(simulation, "request")?.clone();
    let mut regional_zoom = 12.0;
    let terrain_note = if let Some(terrain) = document.get("terrain") {
        let layer = field(field(terrain, "source")?, "layer")?;
        if let Some(Value::Array(bounds)) = field(layer, "stats")?.get("bounds_east_degrees")
            && let [west, south, east, north] = bounds.as_slice()
            && let [Some(west), Some(south), Some(east), Some(north)] =
                [west, south, east, north].map(Value::number)
        {
            regional_zoom = (60.0 / (east - west).max(north - south)).clamp(12.0, 2300.0);
        }
        format!(
            "\n{:.2} m · {} · {}",
            crate::experiment::number(terrain, "elevation_m")?,
            label(terrain, "datum")?,
            label(layer, "scale")?
        )
    } else {
        String::new()
    };
    let message = format!(
        "{formation_name} · {scale}\n{id} · {method} · {units}\nAnalytical uncertainty {uncertainty}\n{:.5}°, {:.5}°{terrain_note}",
        site.lat, site.lon
    );
    with_state(|state| {
        state.choose_body(body);
        state.center(site.lat, site.lon);
        state.camera.zoom = if body == Body::Earth {
            state.camera.zoom.max(regional_zoom)
        } else {
            regional_zoom
        };
        state.selection = Selection::Point(site.lat, site.lon);
        state.mapped_study = Some(MappedStudy {
            body,
            site,
            name: formation_name.to_owned(),
            credit: format!("{source} · {scale} · {id}"),
            request,
            transect_step: 0,
        });
        state.mode = Mode::Atlas;
        state.plate_view = false;
        state.plate_playback = false;
        state.status = format!("{title} · survey and assay verified");
    });
    if simulation.get("format").and_then(Value::text)
        == Some(crate::metapelite::coupled::RESULT_FORMAT)
    {
        with_state(|state| study_view::mount(state, document.clone()));
        return Ok(());
    }
    let choice = unsafe {
        let dialog = alert(title, &message);
        send!(dialog, "addButtonWithTitle:" => Obj, string("View simulation") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Research paper…") => Obj);
        if allow_save {
            send!(dialog, "addButtonWithTitle:" => Obj, string("Save offline project") => Obj);
        }
        send!(dialog, "addButtonWithTitle:" => Obj, string("Close") => Obj);
        let response = send!(dialog, "runModal" => isize);
        release(dialog);
        response
    };
    match choice {
        1000 => present_experiment(simulation),
        1001 => paper_view::open(document)?,
        1002 if allow_save => {
            let panel = unsafe { send!(class(c"NSSavePanel"), "savePanel" => Obj) };
            unsafe {
                send!(panel, "setNameFieldStringValue:" => (), string("project.json") => Obj);
            }
            if let Some(path) = panel_path(panel) {
                crate::experiment::save(&path, document)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn edit_experiment(mut request: Value) {
    use crate::{experiment, metapelite};
    let _pool = Pool::new();
    let result = loop {
        let live = request.get("format").and_then(Value::text) == Some(metapelite::FORMAT);
        let Some(next) = edit_request(request) else {
            return;
        };
        match with_state(|state| {
            experiment::run(&next, state.datasets.iter().map(|item| &item.pack))
        }) {
            Ok(result) => break result,
            Err(err) => {
                experiment_notice("Review experiment inputs", &err);
                if !live {
                    return;
                }
                request = next;
            }
        }
    };
    present_experiment(&result);
}

pub(super) fn present_experiment(result: &Value) {
    use crate::metapelite::coupled;
    use crate::{experiment, metabasite, metamorphic, metapelite, whole_rock};
    let _pool = Pool::new();
    let format = result.get("format").and_then(Value::text);
    let save = if matches!(
        format,
        Some(
            metamorphic::RESULT_FORMAT
                | whole_rock::RESULT_FORMAT
                | metapelite::RESULT_FORMAT
                | metabasite::RESULT_FORMAT
                | coupled::RESULT_FORMAT
        )
    ) {
        let bulk_id = result
            .get("bulk")
            .and_then(|bulk| bulk.get("id"))
            .and_then(Value::text)
            .unwrap_or("Assay site");
        let formation = result
            .get("formation")
            .and_then(|value| value.get("name"))
            .and_then(Value::text)
            .unwrap_or(bulk_id);
        let material = result.get("material");
        let sample = material
            .and_then(|value| value.get("id").or_else(|| value.get("sample_id")))
            .and_then(Value::text)
            .unwrap_or("Sample");
        let mode = material
            .and_then(|value| value.get("volume_percent"))
            .and_then(Value::number)
            .unwrap_or_default();
        let mineral = material
            .and_then(|value| value.get("mineral"))
            .and_then(Value::text)
            .unwrap_or("Al₂SiO₅");
        let note = if format == Some(metapelite::RESULT_FORMAT) {
            let preparation = result.get("bulk_preparation");
            let condition = |key| {
                preparation
                    .and_then(|v| v.get(key))
                    .and_then(Value::number)
                    .unwrap_or_default()
            };
            let water = condition("h2o_g_per_100g_dry");
            let ferric = condition("input_fe3_fraction");
            let flagged = result
                .get("search_limit_frames")
                .and_then(Value::number)
                .unwrap_or_default();
            let caution = if flagged == 0.0 {
                String::new()
            } else {
                format!(" · {flagged:.0} frames reached the search limit")
            };
            format!(
                "{bulk_id} · {water:.2} g H₂O/100 g dry · {:.2}% ferric Fe\nClosed-system Gibbs equilibrium{caution}",
                ferric * 100.0
            )
        } else if format == Some(metabasite::RESULT_FORMAT) {
            let bulk = result.get("bulk");
            let material = bulk
                .and_then(|v| v.get("material"))
                .and_then(Value::text)
                .unwrap_or("Metabasite experimental bulk");
            let interpretation = bulk
                .and_then(|v| v.get("interpretation"))
                .and_then(Value::text)
                .unwrap_or("Calibrated fixed bulk. The waypoints represent separate capsules.");
            format!("{material}\n{interpretation}")
        } else if format == Some(coupled::RESULT_FORMAT) {
            format!("{bulk_id} · {formation}")
        } else if format == Some(whole_rock::RESULT_FORMAT) {
            format!(
                "{formation} · Durham University XRF mean\nModeled equilibrium using the pinned water and oxidation assumptions."
            )
        } else {
            format!(
                "{formation} · {sample} · {mode:.2} vol% {mineral}\nEquilibrium in a closed Al₂SiO₅ pool along the prescribed path."
            )
        };
        let mut transect_step = 0;
        let action = if format == Some(coupled::RESULT_FORMAT) {
            let request = result.get("request");
            let selected = with_state(|state| {
                state
                    .mapped_study
                    .as_ref()
                    .filter(|study| Some(&study.request) == request)
                    .map_or(0, |study| study.transect_step)
            });
            match transect_view::show(result, &note, selected) {
                Ok((action, step)) => {
                    transect_step = step;
                    with_state(|state| {
                        if let Some(study) = state
                            .mapped_study
                            .as_mut()
                            .filter(|study| Some(&study.request) == request)
                        {
                            study.transect_step = step;
                        }
                    });
                    action
                }
                Err(error) => {
                    experiment_notice("Review coupled transect", &error);
                    metamorphic_view::Action::Done
                }
            }
        } else {
            loop {
                match metamorphic_view::show(result, &note) {
                    metamorphic_view::Action::Diagram => {
                        if let Err(error) = diagram_view::show(result) {
                            experiment_notice("Open phase diagram", &error);
                        }
                    }
                    action => break action,
                }
            }
        };
        match action {
            metamorphic_view::Action::Save => true,
            metamorphic_view::Action::Site => {
                if let Some(request) = result.get("request")
                    && let Some(site) = request.get("site")
                    && let Ok(site) = experiment::locate(site)
                {
                    let layer = result.get("formation").and_then(|value| {
                        value
                            .get("record")
                            .filter(|record| record.get("scale").is_some())
                            .or_else(|| value.get("source")?.get("layer"))
                    });
                    let scale = layer
                        .and_then(|value| value.get("scale"))
                        .and_then(Value::text)
                        .unwrap_or("");
                    let source = layer
                        .and_then(|value| value.get("title").or_else(|| value.get("source")))
                        .and_then(Value::text)
                        .unwrap_or("Assay coordinates");
                    let credit = if scale.is_empty() {
                        source.to_owned()
                    } else {
                        format!("{source} · {scale}")
                    };
                    with_state(|state| {
                        state.choose_body(Body::Earth);
                        state.center(site.lat, site.lon);
                        state.camera.zoom = state.camera.zoom.max(4.0);
                        state.selection = Selection::Point(site.lat, site.lon);
                        if !state
                            .mapped_study
                            .as_ref()
                            .is_some_and(|study| &study.request == request)
                        {
                            state.mapped_study = Some(MappedStudy {
                                body: Body::Earth,
                                site,
                                name: formation.to_owned(),
                                credit,
                                request: request.clone(),
                                transect_step,
                            });
                        }
                        state.mode = Mode::Atlas;
                        state.plate_view = false;
                        state.plate_playback = false;
                        state.status = if format == Some(coupled::RESULT_FORMAT) {
                            format!(
                                "Measured assay {bulk_id} · modeled step {}",
                                transect_step + 1
                            )
                        } else {
                            "Mapped metamorphic scenario".into()
                        };
                    });
                }
                false
            }
            _ => false,
        }
    } else {
        let summary = experiment_summary(result);
        choose(
            "Scenario comparison",
            &format!(
                "{summary}\nThe JSON result includes full compositions, balance checks and source observations."
            ),
            &["Save results as JSON".into(), "Done".into()],
        ) == Some(0)
    };
    if save {
        let panel = unsafe {
            let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
            send!(panel, "setNameFieldStringValue:" => (), string("palikoi-experiment.json") => Obj);
            panel
        };
        if let Some(path) = panel_path(panel) {
            let saved = experiment::save(&path, result);
            with_state(|state| {
                state.status = match saved {
                    Ok(()) => "Saved the experiment report.".into(),
                    Err(err) => err,
                }
            });
        }
    }
}

fn experiment_summary(result: &crate::json::Value) -> String {
    use crate::json::Value;
    use std::fmt::Write as _;
    let mut summary = String::new();
    if result.get("format").and_then(Value::text) == Some(crate::mars_norm::RESULT_FORMAT)
        && let Some(Value::Array(frames)) = result.get("frames")
    {
        for frame in frames {
            let Some(iron) = frame.get("ferric_iron_fraction").and_then(Value::number) else {
                continue;
            };
            let Some(norm) = frame.get("norm_wt_percent") else {
                continue;
            };
            let weights = ["nepheline", "clinopyroxene", "olivine"]
                .iter()
                .filter_map(|mineral| {
                    Some(format!("{mineral} {:.2} wt%", norm.get(mineral)?.number()?))
                })
                .collect::<Vec<_>>();
            let _ = writeln!(
                summary,
                "{:.0}% ferric Fe · {}",
                iron * 100.0,
                weights.join(" · ")
            );
        }
        return summary;
    }
    let Some(Value::Array(cases)) = result.get("cases") else {
        return summary;
    };
    for case in cases {
        let name = case.get("name").and_then(Value::text).unwrap_or("Case");
        if let Some(values) = case.get("summary") {
            let temperature = case
                .get("temperature_c")
                .and_then(Value::number)
                .unwrap_or_default();
            let process = values
                .get("net_process")
                .and_then(Value::text)
                .unwrap_or("");
            let change = values
                .get("net_dissolution_molkg")
                .and_then(Value::number)
                .unwrap_or_default();
            let _ = writeln!(
                summary,
                "{name}  |  {temperature:.2} °C  |  {process}  |  {:+.4} mmol/kg net calcite dissolution",
                change * 1000.
            );
        } else if let Some(Value::Array(phases)) = case.get("phases") {
            let changes: Vec<_> = phases
                .iter()
                .filter_map(|phase| {
                    let mineral = phase.get("name")?.text()?;
                    let amount = phase.get("net_precipitation_molkg")?.number()?;
                    (amount.abs() > 1e-12).then(|| {
                        let reaction = if amount > 0.0 {
                            "precipitates"
                        } else {
                            "dissolves"
                        };
                        format!("{mineral} {reaction} {:.4} mmol/kg", amount.abs() * 1000.0)
                    })
                })
                .collect();
            let description = if changes.is_empty() {
                "No resolved mineral change".into()
            } else {
                changes.join(", ")
            };
            let _ = writeln!(summary, "{name}  |  {description}");
        } else if let Some(Value::Array(elements)) = case.get("elements") {
            let concentrations: Vec<_> = elements
                .iter()
                .take(4)
                .filter_map(|element| {
                    Some(format!(
                        "{} {:.3} ppm",
                        element.get("element")?.text()?,
                        element.get("melt_ppm")?.number()?
                    ))
                })
                .collect();
            let _ = writeln!(summary, "{name}  |  Melt {}", concentrations.join(", "));
        }
    }
    summary
}

const METAPELITE_SETTINGS: [(&str, &str); 2] = [
    ("h2o_g_per_100g_dry", "H₂O (g per 100 g dry oxides)"),
    ("fe3_fraction", "Ferric Fe fraction (0–1)"),
];

struct ExperimentEdit {
    text: String,
    import_csv: bool,
    settings: Option<[String; 2]>,
}

fn edit_request(mut request: Value) -> Option<Value> {
    let live = request.get("format").and_then(Value::text) == Some(crate::metapelite::FORMAT);
    if !live {
        let edit = experiment_editor(&request.encode_pretty(), None)?;
        return match crate::json::parse(&edit.text) {
            Ok(value) => Some(value),
            Err(err) => {
                experiment_notice("Review experiment inputs", &err);
                None
            }
        };
    }

    let conditions = match &mut request {
        Value::Object(fields) => fields.remove("conditions"),
        _ => None,
    };
    let mut settings = match conditions {
        Some(Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    let mut text = request.encode_pretty();
    let mut controls =
        METAPELITE_SETTINGS.map(|(key, _)| settings.get(key).map_or(String::new(), Value::encode));
    loop {
        let edit = experiment_editor(&text, Some(&controls))?;
        text = edit.text;
        controls = edit.settings?;
        let candidate: Result<Value, String> = (|| {
            let Value::Object(mut fields) = crate::json::parse(&text)? else {
                return Err("Enter a whole-rock experiment JSON object.".into());
            };
            if fields.contains_key("conditions") {
                return Err("Set water and oxidation in the two fields above the JSON.".into());
            }
            let mut updated = settings.clone();
            for (i, (key, label)) in METAPELITE_SETTINGS.iter().enumerate() {
                let value = controls[i].trim();
                if i == 1 && value.is_empty() {
                    updated.remove(*key);
                } else {
                    let number = value
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| format!("{label} needs a number."))?;
                    updated.insert((*key).to_owned(), number.into());
                }
            }
            if updated != settings || !updated.contains_key("source") {
                updated.insert(
                    "source".to_owned(),
                    "User-entered whole-rock experiment settings".into(),
                );
            }
            fields.insert("conditions".to_owned(), Value::Object(updated));
            Ok(Value::Object(fields))
        })();
        let mut candidate = match candidate {
            Ok(value) => value,
            Err(error) => {
                experiment_notice("Review whole-rock inputs", &error);
                continue;
            }
        };
        if !edit.import_csv {
            return Some(candidate);
        }
        let panel = unsafe { send!(class(c"NSOpenPanel"), "openPanel" => Obj) };
        let Some(path) = panel_path(panel) else {
            continue;
        };
        if let Err(error) = crate::metapelite::import_assay(&mut candidate, &path) {
            experiment_notice("Import whole-rock assay", &error);
        } else if let Value::Object(fields) = &mut candidate
            && let Some(Value::Object(imported)) = fields.remove("conditions")
        {
            settings = imported;
            controls = METAPELITE_SETTINGS
                .map(|(key, _)| settings.get(key).map_or(String::new(), Value::encode));
            text = candidate.encode_pretty();
        }
    }
}

fn experiment_editor(source: &str, settings: Option<&[String; 2]>) -> Option<ExperimentEdit> {
    unsafe {
        let live = settings.is_some();
        let dialog = if live {
            alert(
                "Whole-rock phase equilibrium",
                "Import an assay or edit the dry oxide weights and path knots in the JSON. Leave ferric Fe blank to use measured FeO and Fe₂O₃.",
            )
        } else {
            alert(
                "Edit experiment",
                "Edit the cases and their source data. The experiment guide lists the units, supported processes and atlas input fields.",
            )
        };
        let run = if live {
            "Calculate assemblages"
        } else {
            "Run comparison"
        };
        send!(dialog, "addButtonWithTitle:" => Obj, string(run) => Obj);
        if live {
            send!(dialog, "addButtonWithTitle:" => Obj, string("Import assay CSV…") => Obj);
        }
        send!(dialog, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let frame = Rect::new(0., 0., 630., if live { 305. } else { 372. });
        let scroll =
            send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, frame => Rect);
        let text = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, frame => Rect);
        send!(text, "setRichText:" => (), false => bool);
        send!(text, "setAutomaticQuoteSubstitutionEnabled:" => (), false => bool);
        send!(text, "setAutomaticDashSubstitutionEnabled:" => (), false => bool);
        send!(text, "setString:" => (), string(source) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        let mut controls = [NIL; 2];
        let container = settings.map_or(NIL, |values| {
            let layout = Rect::new(0., 0., frame.w(), frame.h() + 76.);
            let container = send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, layout => Rect);
            send!(container, "addSubview:" => (), scroll => Obj);
            for (i, (_, title)) in METAPELITE_SETTINGS.iter().enumerate() {
                let x = i as f64 * frame.w() * 0.5;
                let name = send!(class(c"NSTextField"), "labelWithString:" => Obj, string(title) => Obj);
                send!(name, "setFrame:" => (), Rect::new(x, frame.h() + 51., 300., 20.) => Rect);
                let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj,
                    Rect::new(x, frame.h() + 20., frame.w() * 0.5 - 14., 24.) => Rect);
                send!(field, "setAccessibilityLabel:" => (), string(title) => Obj);
                send!(field, "setStringValue:" => (), string(&values[i]) => Obj);
                if i == 1 {
                    send!(field, "setPlaceholderString:" => (), string("Use measured speciation") => Obj);
                }
                send!(container, "addSubview:" => (), name => Obj);
                send!(container, "addSubview:" => (), field => Obj);
                controls[i] = field;
            }
            container
        });
        let accessory = if live { container } else { scroll };
        send!(dialog, "setAccessoryView:" => (), accessory => Obj);
        let response = send!(dialog, "runModal" => isize);
        let content = (response == 1000 || (live && response == 1001)).then(|| ExperimentEdit {
            text: rust_string(send!(text, "string" => Obj)),
            import_csv: response == 1001,
            settings: settings
                .map(|_| controls.map(|field| rust_string(send!(field, "stringValue" => Obj)))),
        });
        if live {
            for field in controls {
                release(field);
            }
            release(container);
        }
        release(text);
        release(scroll);
        release(dialog);
        content
    }
}

pub(super) fn edit() {
    let _pool = Pool::new();
    let scenario = with_state(|state| state.run.input);
    unsafe {
        let alert = alert(
            "Calcite reaction inputs",
            "Buffered water at 25 °C. Enter molal values per kilogram of water.",
        );
        send!(alert, "addButtonWithTitle:" => Obj, string("Run model") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let container = send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, Rect::new(0., 0., 430., 240.) => Rect);
        let mut controls = Vec::new();
        for (index, (_, title, getter)) in export::PARAMETERS.iter().enumerate() {
            let y = 211. - index as f64 * 29.;
            let label =
                send!(class(c"NSTextField"), "labelWithString:" => Obj, string(title) => Obj);
            send!(label, "setFrame:" => (), Rect::new(0., y + 2., 257., 21.) => Rect);
            let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(266., y, 161., 23.) => Rect);
            send!(field, "setStringValue:" => (), string(&getter(&scenario).to_string()) => Obj);
            send!(container, "addSubview:" => (), label => Obj);
            send!(container, "addSubview:" => (), field => Obj);
            controls.push(field);
        }
        for pair in controls.windows(2) {
            send!(pair[0], "setNextKeyView:" => (), pair[1] => Obj);
        }
        send!(alert, "setAccessoryView:" => (), container => Obj);
        let response = send!(alert, "runModal" => isize);
        if response == 1000 {
            let numbers = controls
                .iter()
                .map(|&field| {
                    rust_string(send!(field, "stringValue" => Obj))
                        .trim()
                        .parse::<f64>()
                })
                .collect::<Result<Vec<_>, _>>();
            with_state(|state| match numbers {
                Ok(values) => {
                    let value = crate::json::Value::Object(
                        export::PARAMETERS
                            .iter()
                            .zip(values)
                            .map(|((key, _, _), value)| ((*key).into(), value.into()))
                            .collect(),
                    );
                    match export::parse_scenario(&value) {
                        Ok(input) => state.set_run(input, "Custom buffered water".into()),
                        Err(e) => state.status = e,
                    }
                }
                Err(_) => state.status = "Every simulation input requires a number.".into(),
            });
        }
        for field in controls {
            release(field);
        }
        release(container);
        release(alert);
    }
}
