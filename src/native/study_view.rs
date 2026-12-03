mod actions;
mod panes;
mod section;

pub(super) use actions::perform;
pub(super) use actions::prepare_for_project;

pub(super) fn current_radius(state: &State) -> f64 {
    state.study.radius
}

pub(super) fn radius(state: &mut State, radius: f64) {
    state.study.radius = radius;
    state.status = format!("Study search radius · {radius} km");
}

pub(super) fn sensitivity_inputs(
    state: &State,
) -> Result<(String, Vec<super::study_controls::SensitivityInput>), String> {
    let project = selected_project(state).ok_or("Select the bound assay for this action.")?;
    let inputs = crate::project::study::SENSITIVITIES
        .iter()
        .filter_map(|input| {
            input
                .saved_baseline(project)
                .ok()
                .map(|value| (input, value))
        })
        .collect();
    Ok((crate::project::study::digest(project), inputs))
}
pub(super) use panes::panes;
pub(super) use section::draw_section;

use panes::record_summary;
use section::flux_rows;

use super::ffi::{Color, Point, Rect};
use super::ui::{self, ACCENT, LABEL, MUTED, RULE, TEAL, Ui};
use super::{Action as AppAction, Mode, Selection, State, Theme};
use crate::data::Body;
use crate::experiment::{self, Coordinate, field, locate};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::Pack;
use crate::project::study;
use study::{rows, text};

const PAGE: usize = 4;
const COVER: Color = Color(143, 215, 211, 187);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Evidence,
    Model,
    Assistant,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Catalog,
    Sources,
    Layer(usize, usize),
    Tab(Tab),
    Record(usize),
    Page(i32),
    Raw,
    Citation,
    Radius,
    Section,
    Frame(usize),
    Recenter,
    MapRange(bool),
    ProjectSite,
    Attach,
    SavedResult,
    Preview,
    Details,
    Execute,
    Export,
    Paper,
    AskModel,
    Advice,
}

pub(super) struct Workspace {
    pub open: bool,
    pub catalog: bool,
    pub section: bool,
    pub focus: Option<AppAction>,
    tab: Tab,
    radius: f64,
    cache: Option<(Body, f64, f64, f64, usize)>,
    report: Value,
    records: Vec<(usize, usize)>,
    selected: usize,
    source_page: usize,
    project: Option<Value>,
    preview: Option<Value>,
    receipt: Option<Value>,
    pub(super) advice: Option<Value>,
    pub(super) assistant_target: Option<super::study_assistant::review::Attachment>,
    pub(super) assistant_turns: Vec<Value>,
    frame: usize,
    first_open: bool,
}

impl Workspace {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            catalog: false,
            section: false,
            focus: None,
            tab: Tab::Evidence,
            radius: 25.0,
            cache: None,
            report: Value::Null,
            records: Vec::new(),
            selected: 0,
            source_page: 0,
            project: None,
            preview: None,
            receipt: None,
            advice: None,
            assistant_target: None,
            assistant_turns: Vec::new(),
            frame: 0,
            first_open: true,
        }
    }

    fn entry(&self, index: usize) -> Option<(&Value, &Value)> {
        let &(layer, row) = self.records.get(index)?;
        let layer = rows(&self.report, "layers").get(layer)?;
        Some((layer.get("source")?, rows(layer, "records").get(row)?))
    }

    fn current(&self) -> Option<(&Value, &Value)> {
        self.entry(self.selected)
    }
}

pub(super) fn open(state: &mut State) {
    state.mode = Mode::Atlas;
    state.study.open = true;
    state.playback = false;
    state.plate_view = false;
    state.plate_playback = false;
    state.study.focus = None;
    if state.study.first_open {
        if state.online_imagery.enabled {
            state.online_imagery.toggle();
        }
        state.study.first_open = false;
    }
    if !matches!(state.theme, Theme::Imagery | Theme::Relief | Theme::Geology) {
        state.theme = Theme::Imagery;
    }
    state.atlas_cache = None;
}

pub(super) fn mount(state: &mut State, project: Value) {
    open(state);
    state.study.project = Some(project);
    state.study.preview = None;
    state.study.receipt = None;
    state.study.advice = None;
    state.study.section = false;
    state.study.tab = Tab::Evidence;
    state.study.frame = 0;
    state.study.cache = None;
}

pub(super) fn restore(state: &mut State, receipt: Value) {
    state.study.receipt = Some(receipt);
    state.study.tab = Tab::Assistant;
    state.status = "Study receipt verified offline".into();
}

pub(super) fn restore_observations(state: &mut State, report: &Value) -> Result<(), String> {
    let site = locate(field(report, "site")?)?;
    let body = text(report, "body")
        .and_then(|name| Body::ALL.into_iter().find(|body| body.name() == name))
        .ok_or("Unknown study body.")?;
    state.choose_body(body);
    open(state);
    state.center(site.lat, site.lon);
    state.camera.zoom = 35.;
    state.selection = Selection::Point(site.lat, site.lon);
    state.study.radius = experiment::number(report, "radius_km")?;
    state.study.section = false;
    state.study.tab = Tab::Evidence;
    state.study.cache = None;
    state.status = "Study observations verified offline".into();
    Ok(())
}

fn packs(state: &State) -> Vec<&Pack> {
    state
        .datasets
        .iter()
        .map(|installed| &installed.pack)
        .collect()
}

fn layer_visible(state: &State, source: &Value) -> bool {
    let layer = source.get("layer").and_then(|layer| text(layer, "id"));
    state.datasets.iter().any(|installed| {
        Some(installed.pack.id.as_str()) == text(source, "pack")
            && Some(installed.pack.version.as_str()) == text(source, "version")
            && installed
                .pack
                .layers
                .iter()
                .zip(&installed.active)
                .any(|(item, visible)| *visible && Some(item.id.as_str()) == layer)
    })
}

pub(super) fn refresh(state: &mut State) {
    let site = state.selected_coordinate();
    let key = (
        state.body,
        site.lat,
        site.lon,
        state.study.radius,
        state.pack_revision,
    );
    if state.study.cache == Some(key) {
        return;
    }
    let previous = state.study.current().map(|(source, record)| {
        (
            source.clone(),
            record.get("id").cloned(),
            record.get("feature_id").cloned(),
        )
    });
    let report = match study::observe(state.body, site, state.study.radius, &packs(state)) {
        Ok(report) => report,
        Err(error) => {
            state.study.report = Value::Null;
            state.study.records.clear();
            state.study.selected = 0;
            state.study.cache = Some(key);
            state.status = error;
            return;
        }
    };
    let mut entries = Vec::new();
    for (layer_index, layer) in rows(&report, "layers").iter().enumerate() {
        let Some(source) = layer.get("source") else {
            continue;
        };
        if !layer_visible(state, source) {
            continue;
        }
        for (row_index, row) in rows(layer, "records").iter().enumerate() {
            let distance = measure(row, "distance_m").unwrap_or(f64::MAX);
            let rank = match text(row, "kind") {
                Some("assay" | "fossil-collection" | "heat-flow" | "point") if distance < 12.0 => 0,
                Some("polygon" | "grid-cell") => 1,
                Some("heat-flow") => 2,
                _ if text(source.get("layer").unwrap_or(&Value::Null), "record_schema")
                    == Some(crate::packs::public_data::ROCK_SCHEMA) =>
                {
                    2
                }
                _ if row_index == 0 => 3,
                _ => 4,
            };
            entries.push((rank, distance, layer_index, row_index));
        }
    }
    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    let same_site = state
        .study
        .cache
        .is_some_and(|old| (old.0, old.1, old.2) == (key.0, key.1, key.2));
    if !same_site {
        state.study.advice = None;
        state.study.assistant_target = None;
        state.study.assistant_turns.clear();
    }
    state.study.report = report;
    state.study.records = entries
        .into_iter()
        .map(|(_, _, layer, row)| (layer, row))
        .collect();
    state.study.selected = 0;
    if same_site
        && let Some((source, id, feature)) = previous
        && let Some(index) = (0..state.study.records.len()).find(|&index| {
            state.study.entry(index).is_some_and(|(candidate, row)| {
                &source == candidate
                    && id.as_ref() == row.get("id")
                    && feature.as_ref() == row.get("feature_id")
            })
        })
    {
        state.study.selected = index;
    }
    state.study.cache = Some(key);
}

pub(super) fn map_label(state: &State) -> Option<&str> {
    let (_, row) = state.study.current()?;
    (measure(row, "distance_m")? <= 12.0)
        .then(|| text(row, "id"))
        .flatten()
}

pub(super) fn map_pick(state: &State, point: Point, site: Coordinate, region: Rect) -> Coordinate {
    let map = state.atlas_projection(region);
    let radius = (8.0 / map.radius).min(1.0).asin() * state.body.map_radius_m() / 1000.0;
    let Ok(options) = study::observe(state.body, site, radius.clamp(0.001, 100.0), &packs(state))
    else {
        return site;
    };
    rows(&options, "layers")
        .iter()
        .filter(|layer| {
            layer
                .get("source")
                .is_some_and(|source| layer_visible(state, source))
        })
        .flat_map(|layer| rows(layer, "records"))
        .filter(|row| text(row, "relation") == Some("proposed-proximity"))
        .filter_map(|row| {
            let position = locate(row.get("location")?).ok()?;
            let pixel = map.project(Vec3::from_geo(position.lat, position.lon))?;
            let distance = super::distance(point, pixel);
            (distance <= 8.0).then_some((distance, position))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(site, |(_, position)| position)
}

fn measure(object: &Value, key: &str) -> Option<f64> {
    object.get(key).and_then(Value::number)
}

pub(super) fn selected_project(state: &State) -> Option<&Value> {
    let mapped = state.mapped_study.as_ref()?;
    let selected = state.selected_coordinate();
    if mapped.body != state.body
        || (selected.lat - mapped.site.lat).abs() > 1e-9
        || (selected.lon - mapped.site.lon).abs() > 1e-9
    {
        return None;
    }
    state.study.project.as_ref()
}

fn can_attach(state: &State) -> bool {
    if state.study.project.is_some() {
        return false;
    }
    let Some((source, row)) = state.study.current() else {
        return false;
    };
    text(source, "pack") == Some("earth-uk-buchan-observations")
        && source.get("layer").and_then(|layer| text(layer, "id")) == Some("whole-rock")
        && text(row, "kind") == Some("assay")
        && text(row, "id") == Some("43945")
        && measure(row, "distance_m").is_some_and(|distance| distance < 0.01)
}

fn action(action: Action) -> AppAction {
    AppAction::Study(action)
}

fn title(ui: &Ui, rect: Rect, value: &str, size: f64, color: Color) {
    ui.paint.clip(rect, || {
        ui.paint.title(value, rect.x(), rect.y(), size, 0.44, color)
    });
}

fn section_switch(ui: &mut Ui, state: &State, area: Rect) {
    let w = 140.0;
    ui.button(
        Rect::new(area.right() - w - 16., area.y() + 14., w, 33.),
        if state.study.section {
            "Back to map"
        } else {
            "Open section"
        },
        action(Action::Section),
        state.study.section,
    );
}

pub(super) fn map_tools(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    let site = state.selected_coordinate();
    let site_vector = Vec3::from_geo(site.lat, site.lon);
    let map = state.atlas_projection(area);
    // Draw the query footprint on the same sphere as the map.
    let east = Vec3::from_geo(0., site.lon + 90.);
    let north = east.cross(site_vector);
    let angle = state.study.radius * 1000. / state.body.map_radius_m();
    p.clip(area, || {
        for step in (0..80).step_by(2) {
            let points = [step, step + 1].map(|i| {
                let bearing = f64::from(i) * std::f64::consts::TAU / 80.;
                map.project(
                    site_vector * angle.cos()
                        + (east * bearing.cos() + north * bearing.sin()) * angle.sin(),
                )
            });
            if let [Some(a), Some(b)] = points {
                p.line(a, b, COVER, 1.2);
            }
        }
    });
    let x = area.x() + 16.;
    let y = area.y() + 14.;
    let box_w = (area.w() - 183.).clamp(208., 356.);
    p.rounded(
        Rect::new(x, y, box_w, 90.),
        7.,
        Color(20, 30, 42, 242),
        Some(RULE),
    );
    p.title("Study map", x + 12., y + 8., 15., 0.5, LABEL);
    let local = rows(&state.study.report, "layers").iter().any(|layer| {
        layer
            .get("source")
            .is_some_and(|source| layer_visible(state, source))
            && text(layer, "status") == Some("records")
            && rows(layer, "records")
                .iter()
                .any(|row| matches!(text(row, "kind"), Some("polygon" | "grid-cell")))
    });
    let base = if local {
        "Offline overview · source detail at selection"
    } else {
        "Offline overview · no detailed map at selection"
    };
    p.wrap(
        base,
        Rect::new(x + 12., y + 31., box_w - 24., 30.),
        11.5,
        0.,
        MUTED,
    );
    let online = if !state.online_imagery.enabled {
        "Online imagery off"
    } else if state.online_imagery.loading() {
        "Online imagery loading…"
    } else if state.online_imagery.frame.is_some() {
        "Online imagery available"
    } else if state.online_imagery.wants_detail() {
        "Online imagery unavailable"
    } else {
        "Online detail outside provider coverage or zoom"
    };
    p.wrap(
        online,
        Rect::new(x + 12., y + 64., box_w - 24., 25.),
        10.5,
        0.2,
        if state.online_imagery.enabled {
            ACCENT
        } else {
            TEAL
        },
    );
    if selected_project(state).is_some() || flux_rows(state).next().is_some() {
        section_switch(ui, state, area);
    }
    if state.camera.zoom >= 3.0 {
        ui::atlas_scale(p, state, area);
    }
    let controls = [
        ("+", AppAction::Zoom(1.27)),
        ("−", AppAction::Zoom(1. / 1.27)),
        ("Center", action(Action::Recenter)),
    ];
    for (index, (label, action)) in controls.into_iter().enumerate() {
        let r = Rect::new(
            area.right() - 69.,
            area.bottom() - 119. + index as f64 * 34.,
            54.,
            30.,
        );
        ui.button(r, label, action, false);
    }
    let length = if state.study.radius < 1. {
        format!("{:.0} m", state.study.radius * 1000.)
    } else {
        format!("{} km", state.study.radius)
    };
    ui.button(
        Rect::new(x, area.bottom() - 39., 122., 28.),
        &format!("Area · {length}"),
        action(Action::Radius),
        false,
    );
    ui.button(
        Rect::new(x + 130., area.bottom() - 39., 128., 28.),
        if state.online_imagery.enabled {
            "Turn imagery off"
        } else {
            "Request imagery"
        },
        AppAction::OnlineImagery,
        false,
    );
    let site_zoom = state.camera.zoom >= 55.;
    ui.button(
        Rect::new(x + 266., area.bottom() - 39., 101., 28.),
        if site_zoom {
            "Regional view"
        } else {
            "Site view"
        },
        action(Action::MapRange(!site_zoom)),
        false,
    );
    if let Some(frame) = state.online_imagery.frame.as_ref() {
        let provider = frame.provider();
        ui.link(
            Rect::new(x, area.bottom() - 64., 270., 25.),
            provider.name(),
            AppAction::Source(provider.source()),
        );
    }
}

fn role_label(state: &State, source: &Value, row: &Value) -> &'static str {
    let bound = selected_project(state)
        .and_then(|project| project.get("setup")?.get("assay"))
        .is_some_and(|assay| {
            text(assay, "pack") == text(source, "pack")
                && text(assay, "version") == text(source, "version")
                && text(assay, "layer") == source.get("layer").and_then(|layer| text(layer, "id"))
                && text(assay, "sample_id") == text(row, "id")
                && measure(assay, "feature_id") == measure(row, "feature_id")
        });
    if bound {
        return "MODEL INPUT";
    }
    match text(row, "kind") {
        Some("heat-flow") if selected_project(state).is_none() => "OBSERVED FLUX",
        Some("fossil-collection") => "COLLECTION",
        Some("assay") => "ASSAY",
        _ => "CONTEXT",
    }
}

pub(super) fn accessibility_summary(state: &State) -> String {
    let summary = state.study.current().map_or_else(
        || "No active source records at or near the selection.".into(),
        |(source, row)| {
            format!(
                "{}. {}. {}",
                text(row, "label").unwrap_or("Grid cell"),
                role_label(state, source, row),
                record_summary(source, row)
            )
        },
    );
    let frame = selected_project(state)
        .and_then(|project| project.get("simulation"))
        .and_then(|simulation| rows(simulation, "frames").get(state.study.frame))
        .and_then(|frame| {
            Some(format!(
                " Frame {}. {} million years ago. Modeled depth {} kilometres.",
                state.study.frame + 1,
                measure(frame, "age_ma")?,
                measure(frame, "depth_km")?
            ))
        });
    format!("{summary}{}", frame.unwrap_or_default())
}

pub(super) fn frame_step(state: &mut State, direction: isize) {
    let len = selected_project(state)
        .and_then(|project| project.get("simulation"))
        .map_or(0, |sim| rows(sim, "frames").len());
    if !state.study.section || len == 0 {
        return;
    }
    state.study.frame = state
        .study
        .frame
        .saturating_add_signed(direction)
        .min(len.saturating_sub(1));
    if let Some(study) = &mut state.mapped_study {
        study.transect_step = state.study.frame;
    }
}

pub(super) fn assistant_context(state: &State) -> Value {
    let ws = &state.study;
    let selection = std::iter::once(ws.selected)
        .chain((0..ws.records.len()).filter(|index| *index != ws.selected));
    let records = selection
        .filter_map(|index| {
            let (source, record) = ws.entry(index)?;
            let citation =
                text(record, "citation_url").filter(|url| url.starts_with("https://"))?;
            let layer = source.get("layer")?;
            let reference = format!(
                "{}/{}/{:.0}",
                text(source, "pack")?,
                text(layer, "id")?,
                measure(record, "feature_id")?
            );
            Some(Value::object([
                ("id", reference.into()),
                ("pack_id", text(source, "pack")?.into()),
                ("publisher_record_id", text(record, "id")?.into()),
                ("citation_url", citation.into()),
                ("label", text(record, "label")?.into()),
                ("role", role_label(state, source, record).into()),
                ("value", record.get("value").cloned().unwrap_or(Value::Null)),
                ("units", record.get("units").cloned().unwrap_or(Value::Null)),
                (
                    "uncertainty",
                    record.get("uncertainty").cloned().unwrap_or(Value::Null),
                ),
                ("age", record.get("age").cloned().unwrap_or(Value::Null)),
            ]))
        })
        .take(8)
        .collect();
    let project = selected_project(state);
    let frame = project
        .and_then(|project| project.get("simulation"))
        .and_then(|sim| rows(sim, "frames").get(ws.frame))
        .map_or(Value::Null, |frame| {
            Value::object([
                (
                    "age_ma",
                    frame.get("age_ma").cloned().unwrap_or(Value::Null),
                ),
                (
                    "depth_km",
                    frame.get("depth_km").cloned().unwrap_or(Value::Null),
                ),
            ])
        });
    let peak = project
        .and_then(|project| study::peak(project).ok())
        .unwrap_or(Value::Null);
    Value::object([
        ("format", "palikoi-assistant-context/2".into()),
        ("body", state.body.name().into()),
        ("location", study::location(state.selected_coordinate())),
        ("radius_km", ws.radius.into()),
        ("records", Value::Array(records)),
        ("model_frame", frame),
        ("calculated_peak", peak),
        ("can_preview_water", Value::Bool(project.is_some())),
        (
            "prior_advisory_turns",
            Value::Array(ws.assistant_turns.clone()),
        ),
        (
            "preview_parameters",
            Value::Array(assistant_parameters(project)),
        ),
    ])
}

fn assistant_parameters(project: Option<&Value>) -> Vec<Value> {
    let Some(project) = project else {
        return Vec::new();
    };
    let parameter = |name: &str, units: &str, minimum: f64, maximum: f64| {
        Value::object([
            ("name", name.into()),
            ("units", units.into()),
            ("min", minimum.into()),
            ("max", maximum.into()),
        ])
    };
    let mut options = study::SENSITIVITIES
        .iter()
        .filter(|input| input.saved_baseline(project).is_ok())
        .map(|input| parameter(input.key, input.units, input.min, input.max))
        .collect::<Vec<_>>();
    if let Some(Value::Object(oxides)) = project
        .get("simulation")
        .and_then(|model| model.get("request"))
        .and_then(|request| request.get("bulk"))
        .and_then(|bulk| bulk.get("oxides_wt_percent"))
    {
        options.extend(
            oxides
                .keys()
                .map(|oxide| parameter(&format!("oxide.{oxide}"), "wt%", 0., 100.)),
        );
    }
    options
}
