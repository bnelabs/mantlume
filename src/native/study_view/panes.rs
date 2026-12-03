use super::{
    Action, AppAction, COVER, PAGE, Tab, action, can_attach, measure, role_label, selected_project,
    title,
};
use crate::json::Value;
use crate::native::State;
use crate::native::ffi::{Color, Rect};
use crate::native::ui::{CARD, CHROME, LABEL, Layout, MUTED, RULE, TEAL, Ui};
use crate::project::study::{self, rows, text};

pub(in crate::native) fn panes(ui: &mut Ui, state: &State, layout: &Layout) {
    catalog(ui, state, layout.left);
    let pane = layout.right.inset(15.0);
    title(
        ui,
        Rect::new(pane.x(), pane.y(), pane.w(), 27.),
        "Study inspector",
        19.,
        LABEL,
    );
    let label = state.selected_coordinate();
    ui.paint.title(
        &format!("{:.5}°, {:.5}°", label.lat, label.lon),
        pane.x(),
        pane.y() + 29.,
        12.,
        0.22,
        TEAL,
    );
    let tab_w = (pane.w() - 12.) / 3.;
    for (index, (name, tab)) in [
        ("Evidence", Tab::Evidence),
        ("Model", Tab::Model),
        ("Assistant", Tab::Assistant),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            Rect::new(
                pane.x() + index as f64 * (tab_w + 6.),
                pane.y() + 54.,
                tab_w,
                29.,
            ),
            name,
            action(Action::Tab(tab)),
            state.study.tab == tab,
        );
    }
    let area = Rect::new(pane.x(), pane.y() + 99., pane.w(), pane.h() - 99.);
    match state.study.tab {
        Tab::Evidence => evidence(ui, state, area),
        Tab::Model => model(ui, state, area),
        Tab::Assistant => assistant(ui, state, area),
    }
}

fn catalog(ui: &mut Ui, state: &State, area: Rect) {
    let r = area.inset(9.);
    let p = ui.paint;
    let more = if state.study.catalog {
        "Collapse layers"
    } else {
        "Layers"
    };
    ui.button(
        Rect::new(r.x(), r.y() + 4., r.w(), 31.),
        more,
        action(Action::Catalog),
        state.study.catalog,
    );
    ui.button(
        Rect::new(r.x(), r.y() + 43., r.w(), 31.),
        if state.study.catalog {
            "Go to coordinates…"
        } else {
            "Go to"
        },
        AppAction::Locate,
        false,
    );
    ui.button(
        Rect::new(r.x(), r.y() + 82., r.w(), 31.),
        if state.study.catalog {
            "Find a place…"
        } else {
            "Find"
        },
        AppAction::Search,
        false,
    );
    if !state.study.catalog {
        return;
    }
    let layers = state
        .datasets
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.pack.body == state.body)
        .flat_map(|(dataset, entry)| {
            entry
                .pack
                .layers
                .iter()
                .enumerate()
                .map(move |(layer, info)| (dataset, layer, info, entry.active[layer]))
        })
        .collect::<Vec<_>>();
    ui.heading("INSTALLED LAYERS", r.x() + 3., r.y() + 134.);
    let limit = ((r.h() - 220.) / 34.).floor().max(1.) as usize;
    let start =
        (state.study.source_page * limit).min(layers.len().saturating_sub(1) / limit * limit);
    for (index, &(dataset, layer, info, visible)) in
        layers.iter().skip(start).take(limit).enumerate()
    {
        let row = Rect::new(r.x(), r.y() + 155. + index as f64 * 34., r.w(), 31.);
        p.clip(row, || {
            ui.layer(
                row,
                &info.title,
                TEAL,
                visible,
                action(Action::Layer(dataset, layer)),
            )
        });
    }
    if layers.is_empty() {
        p.wrap(
            "Install a pack to add survey and observation layers.",
            Rect::new(r.x() + 3., r.y() + 158., r.w() - 8., 60.),
            12.,
            0.,
            MUTED,
        );
    }
    if layers.len() > limit {
        ui.button(
            Rect::new(r.x(), r.bottom() - 66., r.w(), 27.),
            "More layers",
            action(Action::Sources),
            false,
        );
    }
    ui.button(
        Rect::new(r.x(), r.bottom() - 32., r.w(), 31.),
        "Manage data sources…",
        AppAction::OfflineLayers,
        false,
    );
}

pub(super) fn record_summary(source: &Value, row: &Value) -> String {
    let layer = source.get("layer").unwrap_or(&Value::Null);
    let scale = text(layer, "scale").unwrap_or("Scale unreported");
    let coordinate = measure(row, "position_accuracy_m")
        .map(|m| format!("Position ±{m} m as reported"))
        .or_else(|| {
            measure(row, "position_resolution_m")
                .map(|m| format!("{m} m position grid · accuracy unreported"))
        })
        .unwrap_or_else(|| "Position accuracy unreported".into());
    let kind = text(row, "kind").unwrap_or_default();
    match kind {
        "heat-flow" => {
            let value = measure(row, "value").map_or_else(
                || "Heat flow unreported".into(),
                |value| format!("{value} mW/m²"),
            );
            let uncertainty = measure(row, "uncertainty").map_or_else(
                || "uncertainty unreported".into(),
                |value| format!("±{value} as reported"),
            );
            format!(
                "{value} · {uncertainty}\n{}\n{coordinate}\nDepth and vertical reference unreported",
                text(row, "method").unwrap_or("Method unreported")
            )
        }
        "assay" => {
            let values = row.get("value").unwrap_or(&Value::Null);
            let silica = measure(values, "SiO2").map_or_else(
                || "SiO₂ unreported".into(),
                |value| format!("SiO₂ {value} wt%"),
            );
            let uncertainty = row
                .get("uncertainty")
                .and_then(|value| text(value, "status"))
                .unwrap_or("Analytical uncertainty unreported");
            let quality = row.get("data_quality").unwrap_or(&Value::Null);
            let quality_line = match text(quality, "status") {
                Some("pass") => "Chemistry screen passed".to_owned(),
                Some("unassessed") | None => "Oxide closure unassessed".to_owned(),
                Some(status) => {
                    let findings = rows(quality, "findings")
                        .iter()
                        .filter(|row| text(row, "severity") == Some(status))
                        .count();
                    format!(
                        "Chemistry QA · {findings} {status}{}",
                        if findings == 1 { "" } else { "s" }
                    )
                }
            };
            format!("{quality_line}\n{silica} · Whole-rock assay\n{coordinate}\n{uncertainty}")
        }
        "fossil-collection" => {
            let original = row
                .get("record")
                .and_then(|rec| rec.get("attributes"))
                .and_then(|a| a.get("original"))
                .unwrap_or(&Value::Null);
            let count = measure(original, "occurrences_returned").unwrap_or(0.0);
            format!(
                "{} · {count:.0} occurrences in the snapshot\n{coordinate}",
                text(row, "id").unwrap_or_default()
            )
        }
        "grid-cell" => {
            let value = measure(row, "value").map_or_else(
                || "No data in this cell".into(),
                |value| format!("{value} {}", text(row, "units").unwrap_or("")),
            );
            format!(
                "{value}\n{} · {scale}",
                text(row, "vertical_reference").unwrap_or("Vertical reference unreported")
            )
        }
        "line" | "polygon" => {
            format!("{scale} · Map interpretation\nBoundary uncertainty unreported")
        }
        "apparent-age" => {
            let age = measure(row, "value").map_or_else(
                || "Age unreported".into(),
                |age| format!("{age:.2} Ma apparent date"),
            );
            let error = measure(row, "uncertainty").map_or_else(
                || "Uncertainty unreported".into(),
                |error| format!("±{error:.2} Ma at 2σ"),
            );
            format!(
                "{age} · {error}\n{}\n{coordinate}",
                text(row, "method").unwrap_or("Method unreported")
            )
        }
        _ => format!("{scale}\n{coordinate}"),
    }
}

fn evidence(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    let w = area.w();
    let x = area.x();
    let y = area.y();
    let count = state.study.records.len();
    if count == 0 {
        title(
            ui,
            Rect::new(x, y, w, 27.),
            "No active source records here",
            15.,
            LABEL,
        );
        let summary = if rows(&state.study.report, "layers").is_empty() {
            "The offline overview is available. Install a pack for measurements and survey detail."
        } else {
            "Active layers have no observed points in the area or mapped values at the selection. Inspect the layer coverage to see where each source applies."
        };
        p.wrap(summary, Rect::new(x, y + 36., w, 110.), 12.5, 0., MUTED);
        ui.button(
            Rect::new(x, y + 130., w, 29.),
            "Inspect coverage and sources",
            action(Action::Raw),
            false,
        );
        return;
    }
    ui.heading(&format!("{count} RECORDS AT OR NEAR SELECTION"), x, y);
    let first = state.study.selected / PAGE * PAGE;
    for index in first..(first + PAGE).min(count) {
        let Some((source, row)) = state.study.entry(index) else {
            continue;
        };
        let r = Rect::new(x, y + 24. + (index - first) as f64 * 36., w, 32.);
        let active = index == state.study.selected;
        p.rounded(
            r,
            5.,
            if active { Color::rgb(44, 61, 67) } else { CARD },
            active.then_some(TEAL),
        );
        let id = text(row, "label")
            .or_else(|| text(row, "id"))
            .or_else(|| source.get("layer").and_then(|layer| text(layer, "title")))
            .unwrap_or("Grid cell");
        let role = role_label(state, source, row);
        title(
            ui,
            Rect::new(r.x() + 9., r.y() + 5., r.w() - 107., 23.),
            id,
            12.,
            LABEL,
        );
        p.centered(
            role,
            Rect::new(r.right() - 93., r.y() + 1., 90., 30.),
            9.5,
            0.3,
            if active { TEAL } else { MUTED },
        );
        ui.control(r, &format!("{id}, {role}"), action(Action::Record(index)));
    }
    let nav = y + 172.;
    if count > PAGE {
        ui.button(
            Rect::new(x, nav, 77., 25.),
            "Previous",
            action(Action::Page(-1)),
            false,
        );
        ui.button(
            Rect::new(x + 83., nav, 61., 25.),
            "Next",
            action(Action::Page(1)),
            false,
        );
        p.title(
            &format!("{}–{} of {count}", first + 1, (first + PAGE).min(count)),
            x + 156.,
            nav + 5.,
            11.,
            0.,
            MUTED,
        );
    }
    let Some((source, row)) = state.study.current() else {
        return;
    };
    let body = record_summary(source, row);
    let detail_y = if count > PAGE {
        nav + 35.
    } else {
        y + 29. + (count.min(PAGE) as f64) * 36.
    };
    let detail_h = (area.bottom() - detail_y - 85.).clamp(88., 108.);
    p.rounded(Rect::new(x, detail_y, w, detail_h), 7., CHROME, Some(RULE));
    p.wrap(
        &body,
        Rect::new(x + 10., detail_y + 8., w - 20., detail_h - 12.),
        12.,
        0.,
        LABEL,
    );
    let clause_y = detail_y + detail_h + 6.;
    let record_citation = text(row, "citation_url").or_else(|| {
        source
            .get("layer")
            .and_then(|layer| text(layer, "source_url"))
    });
    if record_citation.is_some_and(|url| url.starts_with("https://")) {
        ui.link(
            Rect::new(x, clause_y, 126., 26.),
            "Publisher source ↗",
            action(Action::Citation),
        );
    }
    ui.link(
        Rect::new(x + 130., clause_y, 134., 26.),
        "Underlying record",
        action(Action::Raw),
    );
    let age = row.get("age").unwrap_or(&Value::Null);
    if let (Some(older), Some(younger)) = (measure(age, "older_ma"), measure(age, "younger_ma"))
        && older > younger
        && clause_y + 64. <= area.bottom()
    {
        p.title(
            &format!("{older}–{younger} Ma · source interval"),
            x,
            clause_y + 28.,
            11.,
            0.19,
            TEAL,
        );
        p.rounded(Rect::new(x, clause_y + 48., w, 8.), 4., COVER, None);
    }
}

fn model(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    let x = area.x();
    let w = area.w();
    let y = area.y();
    if let Some(project) = selected_project(state) {
        title(
            ui,
            Rect::new(x, y, w, 28.),
            "Coupled metapelite transect",
            16.,
            LABEL,
        );
        let id = project
            .get("setup")
            .and_then(|setup| setup.get("assay"))
            .and_then(|assay| text(assay, "sample_id"))
            .unwrap_or("Selected assay");
        let simulation = project.get("simulation").unwrap_or(&Value::Null);
        let params = simulation.get("bulk_preparation").unwrap_or(&Value::Null);
        let water = measure(params, "h2o_g_per_100g_dry").unwrap_or_default();
        let description = format!(
            "INPUT · {id} whole-rock oxides (wt%)\nASSUMED · {water} g water per 100 g dry\nVALIDATION · source assemblage flags\nCONTEXT · mapped unit and regional evidence"
        );
        p.wrap(
            &description,
            Rect::new(x, y + 36., w, 110.),
            12.5,
            0.,
            MUTED,
        );
        if let Ok(peak) = study::peak(project) {
            let summary = peak_summary(&peak);
            p.rounded(Rect::new(x, y + 145., w, 116.), 7., CHROME, Some(RULE));
            p.wrap(
                &summary,
                Rect::new(x + 10., y + 155., w - 20., 97.),
                12.5,
                0.,
                LABEL,
            );
        }
        ui.button(
            Rect::new(x, y + 273., w, 31.),
            "Review linked plots…",
            action(Action::SavedResult),
            false,
        );
        ui.button(
            Rect::new(x, y + 311., w, 31.),
            "Save original project…",
            action(Action::Export),
            false,
        );
        ui.button(
            Rect::new(x, y + 349., w, 31.),
            "Research manuscript…",
            action(Action::Paper),
            false,
        );
    } else if can_attach(state) {
        p.wrap("Use the exact 43945 assay and its survey unit to bind the West Buchan reference calculation.", Rect::new(x, y, w, 80.), 13., 0., LABEL);
        ui.button(
            Rect::new(x, y + 86., w, 32.),
            "Bind West Buchan study",
            action(Action::Attach),
            true,
        );
    } else {
        let message = if state.study.project.is_some() {
            "This selection is outside the bound project's specimen. Return to that specimen to review the model."
        } else if state
            .study
            .current()
            .is_some_and(|(_, row)| text(row, "kind") == Some("heat-flow"))
        {
            "Present-day conductive profile requires registered depth and temperature, conductivity and boundary conditions. Heat flow here is an observation with its reported uncertainty."
        } else if !rows(&state.study.report, "interpretation").is_empty() {
            "Regional correlation is a proposed spatial and age relation. A measured section and collection precision are required to assign a bed."
        } else {
            "Select a supported assay on the map or import a saved coupled transect. Source records remain available for inspection."
        };
        p.wrap(message, Rect::new(x, y, w, 122.), 13., 0., LABEL);
        if state.study.project.is_some() {
            ui.button(
                Rect::new(x, y + 128., w, 31.),
                "Return to project specimen",
                action(Action::ProjectSite),
                true,
            );
        }
    }
}

fn peak_summary(peak: &Value) -> String {
    let t = measure(peak, "temperature_c").unwrap_or_default();
    let p = measure(peak, "pressure_gpa").unwrap_or_default();
    let validation = rows(peak, "observed_presence");
    let missed = validation
        .iter()
        .filter(|item| item.get("above_threshold") == Some(&Value::Bool(false)))
        .filter_map(|row| {
            text(row, "observed_flag").map(|id| if id == "Sil" { "sillimanite" } else { id })
        })
        .collect::<Vec<_>>()
        .join(", ");
    let count = validation
        .iter()
        .filter(|item| item.get("above_threshold") == Some(&Value::Bool(true)))
        .count();
    let status = if validation.is_empty() {
        "Observed phase flags unreported.".into()
    } else if count == validation.len() {
        format!(
            "{count}/{} observed phases above 0.10 wt%.",
            validation.len()
        )
    } else {
        format!(
            "{count}/{} observed phases above 0.10 wt%. Below threshold: {missed}.",
            validation.len()
        )
    };
    format!("{t:.2} °C peak · {p:.4} GPa\n{status}")
}

fn assistant(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    let x = area.x();
    let w = area.w();
    let y = area.y();
    let companion = crate::native::study_assistant::installed();
    if companion {
        let base = area.bottom() - 34.;
        ui.button(
            Rect::new(x, base, w, 29.),
            "Ask research assistant…",
            action(Action::AskModel),
            false,
        );
        if let Some(advice) = &state.study.advice {
            ui.link(
                Rect::new(x, base - 27., 126., 25.),
                if advice
                    .get("prose_verification")
                    .and_then(|prose| text(prose, "status"))
                    == Some("review-needed")
                {
                    "Reply has warnings…"
                } else {
                    "Review reply…"
                },
                action(Action::Advice),
            );
            if (measure(advice, "propose_water_g_per_100g_dry").is_some()
                || !rows(advice, "actions").is_empty())
                && selected_project(state).is_some()
            {
                ui.link(
                    Rect::new(x + 128., base - 27., w - 128., 25.),
                    "Preview suggestion",
                    action(Action::UseAdvice),
                );
            }
        }
    }
    if selected_project(state).is_none() {
        p.wrap("Choose the bound assay to preview a model action. Evidence questions about the current selection can be investigated with the source records.", Rect::new(x, y, w, 100.), 13., 0., LABEL);
        if state.study.project.is_some() {
            ui.button(
                Rect::new(x, y + 116., w, 31.),
                "Return to project specimen",
                action(Action::ProjectSite),
                true,
            );
        }
        return;
    }
    p.wrap(
        "Explain this specimen’s mineral assemblage.",
        Rect::new(x, y, w, 52.),
        16.,
        0.39,
        LABEL,
    );
    p.title("Local study tools", x, y + 49., 11.5, 0.25, TEAL);
    if let Some(receipt) = &state.study.receipt
        && state.study.preview.is_none()
    {
        let comparison = receipt.get("comparison").unwrap_or(&Value::Null);
        let baseline = comparison.get("baseline").unwrap_or(&Value::Null);
        let revised = comparison.get("revised").unwrap_or(&Value::Null);
        let body = format!(
            "REFERENCE\n{}\n\nREVISED\n{}",
            peak_summary(baseline),
            peak_summary(revised)
        );
        p.wrap(&body, Rect::new(x, y + 82., w, 159.), 12.5, 0., LABEL);
        ui.button(
            Rect::new(x, y + 248., w, 31.),
            "Save cited study receipt…",
            action(Action::Export),
            true,
        );
        ui.button(
            Rect::new(x, y + 284., w, 31.),
            "Review full comparison…",
            action(Action::Details),
            false,
        );
        ui.button(
            Rect::new(x, y + 320., w, 31.),
            "Preview another assumption…",
            action(Action::Preview),
            false,
        );
    } else if let Some(preview) = &state.study.preview {
        let change = preview
            .get("plan")
            .and_then(|plan| plan.get("change"))
            .unwrap_or(&Value::Null);
        let base = measure(change, "baseline").unwrap_or_default();
        let next = measure(change, "proposed").unwrap_or_default();
        let key = text(change, "input").unwrap_or_default();
        let label = study::SENSITIVITIES
            .iter()
            .find(|input| input.key == key)
            .map_or(key, |input| input.label);
        let units = text(change, "units").unwrap_or_default();
        let body = format!(
            "{label}\n{base} → {next} {units}\n\nUses the bound assay and changes one input. Returns a separate project and a comparison against reported phase presence."
        );
        p.wrap(&body, Rect::new(x, y + 81., w, 153.), 12.5, 0., LABEL);
        ui.button(
            Rect::new(x, y + 244., w, 31.),
            "Inspect inputs and citations…",
            action(Action::Details),
            false,
        );
        ui.button(
            Rect::new(x, y + 282., w, 31.),
            "Approve and run",
            action(Action::Execute),
            true,
        );
        ui.button(
            Rect::new(x, y + 320., w, 31.),
            "Change assumption…",
            action(Action::Preview),
            false,
        );
    } else {
        p.wrap("Compare the measured assemblage with the modeled peak. Preview a change to one input and replay the solver with the original study preserved.", Rect::new(x, y + 81., w, 124.), 13., 0., MUTED);
        ui.button(
            Rect::new(x, y + 196., w, 33.),
            "Preview sensitivity…",
            action(Action::Preview),
            true,
        );
    }
}
