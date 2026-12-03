use super::{Action, PAGE, Tab, can_attach, measure, packs, selected_project};
use crate::experiment::{self, field};
use crate::json::Value;
use crate::native::ffi::{Obj, class, send, string};
use crate::native::terrain_view::decimal_field;
use crate::native::{Selection, with_state};
use crate::project::{self, study};
use study::text;

pub(in crate::native) fn perform(control: Action) {
    let result = match control {
        Action::Raw => {
            show_records();
            Ok(())
        }
        Action::Citation => {
            show_citation();
            Ok(())
        }
        Action::SavedResult => saved_result(),
        Action::Attach => attach(),
        Action::Preview => preview(),
        Action::Details => {
            show_details();
            Ok(())
        }
        Action::Execute => execute(),
        Action::Export => export(),
        Action::Paper => with_project(crate::native::paper_view::open),
        Action::AskModel => crate::native::study_assistant::ask(),
        Action::Advice => {
            if let Some(advice) = with_state(|state| state.study.advice.clone()) {
                crate::native::show_source_records(
                    "Research assistant reply",
                    "Review the answer and its record citations.",
                    &advice.encode_pretty(),
                );
            }
            Ok(())
        }
        Action::UseAdvice => {
            let proposals = with_state(|state| {
                let Some(advice) = state.study.advice.as_ref() else {
                    return Vec::new();
                };
                let mut proposals = study::rows(advice, "actions")
                    .iter()
                    .filter_map(|proposal| {
                        let parameter = study::sensitivity(text(proposal, "parameter")?).ok()?;
                        let value = measure(proposal, "value")?;
                        Some((parameter, value))
                    })
                    .collect::<Vec<_>>();
                if proposals.is_empty()
                    && let Some(value) = measure(advice, "propose_water_g_per_100g_dry")
                    && let Ok(parameter) = study::sensitivity("h2o_g_per_100g_dry")
                {
                    proposals.push((parameter, value));
                }
                proposals
            });
            let entries = proposals
                .iter()
                .map(|(input, value)| format!("{} · {value} {}", input.label, input.units))
                .collect::<Vec<_>>();
            let selected = match proposals.len() {
                0 => None,
                1 => Some(0),
                _ => crate::native::choose(
                    "Review model suggestions",
                    "Choose a proposed change to prepare its deterministic preview.",
                    &entries,
                ),
            };
            if let Some(index) = selected
                && let Some((input, value)) = proposals.get(index)
            {
                prepare_preview(input.key, *value)
            } else {
                Ok(())
            }
        }
        Action::Radius => {
            set_radius();
            Ok(())
        }
        _ => with_state(|state| {
            match control {
                Action::Catalog => state.study.catalog = !state.study.catalog,
                Action::Sources => {
                    let count = state
                        .datasets
                        .iter()
                        .map(|pack| pack.active.len())
                        .sum::<usize>();
                    state.study.source_page = (state.study.source_page + 1) % (count + 1);
                    let h = state.layout().left.h() - 18.;
                    let limit = ((h - 220.) / 34.).floor().max(1.) as usize;
                    let count = state
                        .datasets
                        .iter()
                        .filter(|pack| pack.pack.body == state.body)
                        .map(|pack| pack.active.len())
                        .sum::<usize>();
                    state.study.source_page %= count.div_ceil(limit).max(1);
                }
                Action::Layer(dataset, layer) => {
                    if let Some(value) = state
                        .datasets
                        .get_mut(dataset)
                        .and_then(|entry| entry.active.get_mut(layer))
                    {
                        *value = !*value;
                        state.rebuild_pack_view();
                    }
                }
                Action::Tab(tab) => state.study.tab = tab,
                Action::Record(index) => {
                    state.study.selected = index.min(state.study.records.len().saturating_sub(1));
                    state.study.advice = None;
                }
                Action::Page(dir) => {
                    let page = (state.study.selected / PAGE)
                        .saturating_add_signed(dir as isize)
                        .min(state.study.records.len().saturating_sub(1) / PAGE);
                    state.study.selected = page * PAGE;
                }
                Action::Section => state.study.section = !state.study.section,
                Action::Frame(index) => {
                    state.study.frame = index;
                    if let Some(study) = &mut state.mapped_study {
                        study.transect_step = index;
                    }
                }
                Action::Recenter => {
                    let point = state.selected_coordinate();
                    state.center(point.lat, point.lon);
                }
                Action::MapRange(site) => {
                    let point = state.selected_coordinate();
                    state.center(point.lat, point.lon);
                    state.camera.zoom = if site { 285.0 } else { 12.0 };
                }
                Action::ProjectSite => {
                    if let Some((body, site)) = state
                        .mapped_study
                        .as_ref()
                        .map(|study| (study.body, study.site))
                    {
                        state.choose_body(body);
                        state.center(site.lat, site.lon);
                        state.selection = Selection::Point(site.lat, site.lon);
                        state.study.section = false;
                    }
                }
                _ => {}
            }
            Ok(())
        }),
    };
    if let Err(error) = result {
        crate::native::experiment_notice("Study workspace", &error);
    }
}

fn set_radius() {
    let initial = with_state(|state| state.study.radius.to_string());
    if let Some(input) = crate::native::text_input(
        "Study area",
        "Search for source points within 0.001–500 km of the selected location.",
        &initial,
    ) {
        match input.trim().replace(',', ".").parse::<f64>() {
            Ok(radius) if (0.001..=500.0).contains(&radius) => {
                with_state(|state| state.study.radius = radius)
            }
            _ => crate::native::experiment_notice(
                "Study area",
                "Enter a radius between 0.001 and 500 km.",
            ),
        }
    }
}

fn show_records() {
    let (name, value) = with_state(|state| {
        state.study.current().map_or_else(
            || ("Layer coverage".into(), state.study.report.clone()),
            |(source, record)| {
                let label = text(record, "label").unwrap_or("Source record").to_owned();
                (
                    label,
                    Value::object([
                        ("source", source.clone()),
                        ("observation", record.clone()),
                        (
                            "regional_relations",
                            state
                                .study
                                .report
                                .get("interpretation")
                                .cloned()
                                .unwrap_or(Value::Null),
                        ),
                    ]),
                )
            },
        )
    });
    crate::native::show_source_records("Study evidence", &name, &value.encode_pretty());
}

fn show_citation() {
    let citation = with_state(|state| {
        state.study.current().and_then(|(source, record)| {
            text(record, "citation_url")
                .or_else(|| {
                    source
                        .get("layer")
                        .and_then(|layer| text(layer, "source_url"))
                })
                .map(str::to_owned)
        })
    });
    if let Some(url) = citation {
        crate::native::open_source(&url);
    }
}

fn with_project(f: impl FnOnce(&Value) -> Result<(), String>) -> Result<(), String> {
    let project = with_state(|state| selected_project(state).cloned())
        .ok_or("Select the bound assay for this action.")?;
    f(&project)
}

fn attach() -> Result<(), String> {
    let setup = crate::json::parse(include_str!(
        "../../../examples/buchan-kinnairdy-coupled-setup.json"
    ))?;
    let project = with_state(|state| {
        if !can_attach(state) {
            return Err("Select assay 43945 from its original source pack.".into());
        }
        project::create(&setup, &packs(state))
    })?;
    crate::native::review_project(&project, false)
}

fn saved_result() -> Result<(), String> {
    with_project(|project| {
        crate::native::present_experiment(field(project, "simulation")?);
        with_state(|state| {
            if let Some(study) = &state.mapped_study {
                state.study.frame = study.transect_step;
            }
            state.study.open = true;
        });
        Ok(())
    })
}

fn preview() -> Result<(), String> {
    let choices = study::SENSITIVITIES
        .iter()
        .map(|input| input.label.into())
        .collect::<Vec<_>>();
    let Some(index) = crate::native::choose(
        "Preview sensitivity",
        "Choose one input to vary in the coupled model.",
        &choices,
    ) else {
        return Ok(());
    };
    let input = &study::SENSITIVITIES[index];
    let baseline = with_state(|state| {
        let project = selected_project(state).ok_or("Select the bound assay for this action.")?;
        input.saved_baseline(project)
    })?;
    let prompt = format!(
        "Enter a value from {} to {} {}. The original study stays available.",
        input.min, input.max, input.units
    );
    let Some(entry) = crate::native::text_input(input.label, &prompt, &baseline.to_string()) else {
        return Ok(());
    };
    prepare_preview(input.key, decimal_field(&entry, input.label)?)
}

fn prepare_preview(key: &str, proposed: f64) -> Result<(), String> {
    with_state(|state| {
        let project = selected_project(state).ok_or("Select the bound assay for this action.")?;
        state.study.preview = Some(study::approval_preview_for(
            project,
            key,
            proposed,
            &packs(state),
        )?);
        state.status = "Review the preview before approving execution.".into();
        Ok(())
    })
}

fn show_details() {
    let value = with_state(|state| {
        state.study.preview.clone().or_else(|| {
            let receipt = state.study.receipt.as_ref()?;
            Some(Value::object([
                ("plan", field(receipt, "plan").ok()?.clone()),
                ("comparison", field(receipt, "comparison").ok()?.clone()),
                (
                    "approved_plan_sha256",
                    field(receipt, "approved_plan_sha256").ok()?.clone(),
                ),
            ]))
        })
    });
    if let Some(value) = value {
        crate::native::show_source_records(
            "Study plan and comparison",
            "Observed inputs, assumptions, sources and model identity",
            &value.encode_pretty(),
        );
    }
}

fn execute() -> Result<(), String> {
    with_state(|state| {
        let project = selected_project(state).ok_or("Select the bound assay for this action.")?;
        let preview = state
            .study
            .preview
            .as_ref()
            .ok_or("Prepare a study preview first.")?;
        let receipt = study::execute(
            project,
            field(preview, "plan")?,
            experiment::label(preview, "plan_sha256")?,
            &packs(state),
        )?;
        state.study.preview = None;
        state.study.receipt = Some(receipt);
        state.status = "Comparison complete · ready for cited export".into();
        Ok(())
    })
}

fn export() -> Result<(), String> {
    let (name, value) = with_state(|state| match state.study.tab {
        Tab::Assistant if state.study.receipt.is_some() => {
            ("palikoi-study-receipt.json", state.study.receipt.clone())
        }
        Tab::Model if selected_project(state).is_some() => {
            ("palikoi-project.json", selected_project(state).cloned())
        }
        _ => (
            "palikoi-study-observations.json",
            Some(state.study.report.clone()),
        ),
    });
    let value = value.ok_or("Run the study or select a saved project before exporting.")?;
    let panel: Obj = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save study evidence") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(name) => Obj);
        panel
    };
    if let Some(path) = crate::native::panel_path(panel) {
        study::save(&path, &value)?;
        with_state(|state| state.status = format!("Saved {}", path.display()));
    }
    Ok(())
}
