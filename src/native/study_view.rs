use super::ffi::{Color, Obj, Point, Rect, class, send, string};
use super::ui::{self, ACCENT, CARD, CHROME, LABEL, Layout, MUTED, RULE, TEAL, Ui};
use super::{Action as AppAction, Mode, Selection, State, Theme, with_state};
use crate::data::Body;
use crate::experiment::{self, Coordinate, field, locate};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::Pack;
use crate::project::{self, study};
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
    UseAdvice,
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
    let report = study::observe(state.body, site, state.study.radius, &packs(state));
    let mut entries = Vec::new();
    for (layer_index, layer) in rows(&report, "layers").iter().enumerate() {
        let source = layer.get("source").expect("study layer source");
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
    let options = study::observe(state.body, site, radius.clamp(0.001, 100.0), &packs(state));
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

fn selected_project(state: &State) -> Option<&Value> {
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

pub(super) fn panes(ui: &mut Ui, state: &State, layout: &Layout) {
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

fn record_summary(source: &Value, row: &Value) -> String {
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
            let value = measure(row, "value").expect("heat-flow record");
            let uncertainty = measure(row, "uncertainty").map_or_else(
                || "uncertainty unreported".into(),
                |value| format!("±{value} as reported"),
            );
            format!(
                "{value} mW/m² · {uncertainty}\n{}\n{coordinate}\nDepth and vertical reference unreported",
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
            format!("{silica} · Whole-rock assay\n{coordinate}\n{uncertainty}")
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
        let (source, row) = state.study.entry(index).expect("record index");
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
    let companion = super::study_assistant::installed();
    if companion {
        let base = area.bottom() - 34.;
        ui.button(
            Rect::new(x, base, w, 29.),
            "Ask local model…",
            action(Action::AskModel),
            false,
        );
        if let Some(advice) = &state.study.advice {
            ui.link(
                Rect::new(x, base - 27., 126., 25.),
                "Review advice…",
                action(Action::Advice),
            );
            if measure(advice, "propose_water_g_per_100g_dry").is_some()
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
            "REFERENCE\n{}\n\nREVISED WATER\n{}",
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
        let body = format!(
            "Water assumption\n{base} → {next} g per 100 g dry oxides\n\nUses the bound assay and fixed burial, heat and extraction controls. Returns a separate project and a comparison against reported phase presence."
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
        p.wrap("Compare the measured assemblage with the modeled peak. Preview one retained-water change and replay the same solver with the original study preserved.", Rect::new(x, y + 81., w, 124.), 13., 0., MUTED);
        ui.button(
            Rect::new(x, y + 196., w, 33.),
            "Preview water sensitivity…",
            action(Action::Preview),
            true,
        );
    }
}

fn flux_rows(state: &State) -> impl Iterator<Item = &Value> {
    let subject = state
        .study
        .current()
        .filter(|(_, row)| text(row, "kind") == Some("heat-flow"));
    subject.into_iter().flat_map(|(source, _)| {
        rows(&state.study.report, "layers")
            .iter()
            .filter(move |layer| layer.get("source") == Some(source))
            .flat_map(|layer| rows(layer, "records"))
            .filter(|row| text(row, "kind") == Some("heat-flow"))
    })
}

pub(super) fn draw_section(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    p.fill(area, CHROME);
    section_switch(ui, state, area);
    let plot = Rect::new(
        area.x() + 83.,
        area.y() + 132.,
        area.w() - 129.,
        area.h() - 234.,
    );
    let heading = |name: &str, subtitle: &str| {
        p.title(name, area.x() + 22., area.y() + 21., 22., 0.52, LABEL);
        p.wrap(
            subtitle,
            Rect::new(area.x() + 22., area.y() + 55., area.w() - 44., 52.),
            13.,
            0.,
            MUTED,
        );
    };
    if let Some(simulation) = selected_project(state).and_then(|project| project.get("simulation"))
    {
        heading(
            "Burial section",
            "Prescribed depth below surface · current model frame",
        );
        let frames = rows(simulation, "frames");
        if frames.is_empty() {
            return;
        }
        let last = frames.len() - 1;
        let elapsed = measure(&frames[last], "elapsed_myr")
            .unwrap_or(1.0)
            .max(1e-6);
        let depth = frames
            .iter()
            .filter_map(|row| measure(row, "depth_km"))
            .fold(0., f64::max)
            .ceil()
            .max(1.);
        let position = |row: &Value| Point {
            x: plot.x() + plot.w() * measure(row, "elapsed_myr").unwrap_or(0.) / elapsed,
            y: plot.y() + plot.h() * measure(row, "depth_km").unwrap_or(0.) / depth,
        };
        axes(p, plot, depth, "km", true);
        p.path(frames.iter().map(|row| Some(position(row))), TEAL, 2.3);
        let selected = state.study.frame.min(last);
        let current = &frames[selected];
        for (index, frame) in frames.iter().enumerate() {
            let pt = position(frame);
            let age = measure(frame, "age_ma").unwrap_or_default();
            let level = measure(frame, "depth_km").unwrap_or_default();
            p.circle(
                pt,
                if index == selected { 6. } else { 2.1 },
                if index == selected { ACCENT } else { TEAL },
                None,
            );
            let hit = Rect::new(pt.x - 6., pt.y - 9., 12., 18.);
            ui.control(
                hit,
                &format!("Frame {}, {age:.2} Ma, {level:.2} km", index + 1),
                action(Action::Frame(index)),
            );
        }
        let age = measure(current, "age_ma").unwrap_or_default();
        let level = measure(current, "depth_km").unwrap_or_default();
        let temp = measure(current, "temperature_c").unwrap_or_default();
        p.title(
            &format!(
                "Frame {} of {} · {age:.2} Ma · {level:.2} km · {temp:.1} °C",
                selected + 1,
                frames.len()
            ),
            area.x() + 22.,
            area.bottom() - 67.,
            12.5,
            0.22,
            LABEL,
        );
        let first_age = measure(&frames[0], "age_ma").unwrap_or_default();
        let last_age = measure(&frames[last], "age_ma").unwrap_or_default();
        p.title(
            &format!("{first_age:.2} Ma"),
            plot.x(),
            plot.bottom() + 11.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            &format!("{last_age:.2} Ma"),
            plot.right() - 65.,
            plot.bottom() + 11.,
            11.,
            0.,
            MUTED,
        );
    } else {
        heading(
            "Heat-flow section",
            "Observed sites projected onto a north–south profile. Depth and in-situ conductivity are unreported.",
        );
        let anchor = state.selected_coordinate();
        let scale = state.body.map_radius_m() * 1.0_f64.to_radians() / 1000.0;
        let points = flux_rows(state)
            .filter_map(|row| {
                Some((
                    row,
                    locate(row.get("location")?).ok()?,
                    measure(row, "value")?,
                ))
            })
            .collect::<Vec<_>>();
        let extent = points
            .iter()
            .map(|(_, site, _)| (site.lat - anchor.lat).abs() * scale)
            .fold(1., f64::max)
            * 1.15;
        let maximum = (points
            .iter()
            .map(|(row, _, value)| value + measure(row, "uncertainty").unwrap_or_default())
            .fold(10., f64::max)
            / 10.)
            .ceil()
            * 10.;
        axes(p, plot, maximum, "mW/m²", false);
        for (row, location, value) in points {
            let km = (location.lat - anchor.lat) * scale;
            let x = plot.x() + (km / extent + 1.) * 0.5 * plot.w();
            let y = plot.bottom() - value / maximum * plot.h();
            if let Some(uncertainty) = measure(row, "uncertainty") {
                let error = uncertainty / maximum * plot.h();
                p.line(
                    Point { x, y: y - error },
                    Point { x, y: y + error },
                    ACCENT,
                    1.5,
                );
                for yy in [y - error, y + error] {
                    p.line(
                        Point { x: x - 4., y: yy },
                        Point { x: x + 4., y: yy },
                        ACCENT,
                        1.3,
                    );
                }
            }
            p.circle(Point { x, y }, 4., TEAL, Some(CHROME));
            let id = text(row, "id").unwrap_or("");
            title(
                ui,
                Rect::new((x + 8.).min(plot.right() - 85.), y - 18., 90., 25.),
                id,
                10.5,
                LABEL,
            );
            if let Some(index) = (0..state.study.records.len()).find(|&index| {
                state
                    .study
                    .entry(index)
                    .is_some_and(|(_, record)| record == row)
            }) {
                ui.control(
                    Rect::new(x - 8., y - 9., 16., 18.),
                    &format!("{id}, {value} mW per square metre"),
                    action(Action::Record(index)),
                );
            }
        }
        p.title(
            &format!("{extent:.1} km south"),
            plot.x(),
            plot.bottom() + 12.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            &format!("{extent:.1} km north"),
            plot.right() - 88.,
            plot.bottom() + 12.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            "GFZ / IHFC · bars show reported value uncertainty",
            area.x() + 22.,
            area.bottom() - 62.,
            12.,
            0.25,
            TEAL,
        );
    }
}

fn axes(p: &super::ffi::Painter, plot: Rect, maximum: f64, units: &str, invert: bool) {
    for tick in 0..=4 {
        let fraction = f64::from(tick) / 4.;
        let y = plot.y() + fraction * plot.h();
        p.line(
            Point { x: plot.x(), y },
            Point { x: plot.right(), y },
            RULE,
            1.,
        );
        let value = maximum * if invert { fraction } else { 1. - fraction };
        p.title(
            &format!("{value:.1}"),
            plot.x() - 42.,
            y - 8.,
            10.5,
            0.,
            MUTED,
        );
    }
    p.title(units, plot.x() - 54., plot.y() - 27., 11., 0.25, TEAL);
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

pub(super) fn perform(control: Action) {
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
        Action::Paper => with_project(super::paper_view::open),
        Action::AskModel => super::study_assistant::ask(),
        Action::Advice => {
            if let Some(advice) = with_state(|state| state.study.advice.clone()) {
                super::show_source_records(
                    "Local model advice",
                    "Review the answer and its record citations.",
                    &advice.encode_pretty(),
                );
            }
            Ok(())
        }
        Action::UseAdvice => {
            let water = with_state(|state| {
                state
                    .study
                    .advice
                    .as_ref()
                    .and_then(|advice| measure(advice, "propose_water_g_per_100g_dry"))
            });
            water
                .ok_or_else(|| "The selected advice has no retained-water proposal.".into())
                .and_then(prepare_preview)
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
        super::experiment_notice("Study workspace", &error);
    }
}

fn set_radius() {
    let initial = with_state(|state| state.study.radius.to_string());
    if let Some(input) = super::text_input(
        "Study area",
        "Search for source points within 0.001–500 km of the selected location.",
        &initial,
    ) {
        match input.trim().replace(',', ".").parse::<f64>() {
            Ok(radius) if (0.001..=500.0).contains(&radius) => {
                with_state(|state| state.study.radius = radius)
            }
            _ => super::experiment_notice("Study area", "Enter a radius between 0.001 and 500 km."),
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
    super::show_source_records("Study evidence", &name, &value.encode_pretty());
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
        super::open_source(&url);
    }
}

fn with_project(f: impl FnOnce(&Value) -> Result<(), String>) -> Result<(), String> {
    let project = with_state(|state| selected_project(state).cloned())
        .ok_or("Select the bound assay for this action.")?;
    f(&project)
}

fn attach() -> Result<(), String> {
    let setup = crate::json::parse(include_str!(
        "../../examples/buchan-kinnairdy-coupled-setup.json"
    ))?;
    let project = with_state(|state| {
        if !can_attach(state) {
            return Err("Select assay 43945 from its original source pack.".into());
        }
        project::create(&setup, &packs(state))
    })?;
    super::review_project(&project, false)
}

fn saved_result() -> Result<(), String> {
    with_project(|project| {
        super::present_experiment(field(project, "simulation")?);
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
    let Some(entry) = super::text_input(
        "Preview water sensitivity",
        "Retained water in grams per 100 g dry oxides. The original study stays available.",
        "0.75",
    ) else {
        return Ok(());
    };
    let water: f64 = entry
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| "Enter a numeric retained-water amount.")?;
    prepare_preview(water)
}

fn prepare_preview(water: f64) -> Result<(), String> {
    with_state(|state| {
        let project = selected_project(state).ok_or("Select the bound assay for this action.")?;
        state.study.preview = Some(study::approval_preview(project, water, &packs(state))?);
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
        super::show_source_records(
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
            ("mantlume-study-receipt.json", state.study.receipt.clone())
        }
        Tab::Model if selected_project(state).is_some() => {
            ("mantlume-project.json", selected_project(state).cloned())
        }
        _ => (
            "mantlume-study-observations.json",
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
    if let Some(path) = super::panel_path(panel) {
        study::save(&path, &value)?;
        with_state(|state| state.status = format!("Saved {}", path.display()));
    }
    Ok(())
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
        ("format", "mantlume-local-assistant-context/1".into()),
        ("body", state.body.name().into()),
        ("location", study::location(state.selected_coordinate())),
        ("radius_km", ws.radius.into()),
        ("records", Value::Array(records)),
        ("model_frame", frame),
        ("calculated_peak", peak),
        ("can_preview_water", Value::Bool(project.is_some())),
    ])
}
