use super::ffi::{Color, Painter, Point, Rect};
use super::pack_view;
use super::scene::{self, Projection, SPACE};
use super::study_view;
use super::{Action, Hit, Layer, Mode, PAPER, PlateBoundary, Selection, State, Theme};
use crate::crystal::{self, Element};
use crate::data::{self, Body, FIELD_NOTES, ROCK_CLASSES};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::Dataset;
use crate::science::MODEL;

pub(super) const CHROME: Color = Color::rgb(23, 31, 42);
pub(super) const PANEL: Color = Color::rgb(26, 35, 46);
pub(super) const CARD: Color = Color::rgb(31, 42, 55);
pub(super) const RULE: Color = Color::rgb(54, 68, 85);
pub(super) const LABEL: Color = Color::rgb(237, 238, 238);
pub(super) const MUTED: Color = Color::rgb(173, 187, 204);
pub(super) const QUIET: Color = Color::rgb(136, 157, 178);
pub(super) const ACCENT: Color = Color::rgb(244, 174, 131);
pub(super) const TEAL: Color = Color::rgb(119, 200, 197);
const RUST: Color = Color::rgb(193, 132, 117);
const MOTTO: &str = "To those who lit the way by asking, and those who will ask again.";
const PLATE_STYLES: [(PlateBoundary, &str, Color, f64); 3] = [
    (
        PlateBoundary::Other,
        "Other boundaries",
        Color(138, 168, 200, 157),
        0.85,
    ),
    (
        PlateBoundary::Ridge,
        "Mid-ocean ridges",
        Color(110, 216, 208, 228),
        1.4,
    ),
    (
        PlateBoundary::Subduction,
        "Subduction zones",
        Color(247, 159, 122, 241),
        1.5,
    ),
];

pub struct Layout {
    pub head: Rect,
    pub left: Rect,
    pub middle: Rect,
    pub right: Rect,
    pub foot: Rect,
}

impl Layout {
    pub fn new(bounds: Rect) -> Self {
        let left = (bounds.w() * 0.176).clamp(201., 267.);
        let right = (bounds.w() * 0.235).clamp(250., 348.);
        Self::panes(bounds, left, right)
    }

    pub(super) fn for_state(state: &State, bounds: Rect) -> Self {
        if state.mode == Mode::Atlas && state.study.open {
            let left = if state.study.catalog { 192. } else { 62. };
            let right = (bounds.w() * 0.272).clamp(306., 365.);
            Self::panes(bounds, left, right)
        } else {
            Self::new(bounds)
        }
    }

    fn panes(bounds: Rect, left: f64, right: f64) -> Self {
        let bottom = (bounds.h() - 100.).max(1.);
        Self {
            head: Rect::new(0., 0., bounds.w(), 61.),
            left: Rect::new(0., 61., left, bottom),
            middle: Rect::new(left, 61., (bounds.w() - left - right).max(1.), bottom),
            right: Rect::new(bounds.w() - right, 61., right, bottom),
            foot: Rect::new(0., 61. + bottom, bounds.w(), 39.),
        }
    }
}

pub(super) struct Ui<'a> {
    pub(super) paint: &'a Painter,
    hits: Vec<Hit>,
}

impl<'a> Ui<'a> {
    pub(super) fn click(&mut self, rect: Rect, action: Action) {
        self.hits.push(Hit {
            rect,
            action,
            label: None,
        });
    }

    pub(super) fn control(&mut self, rect: Rect, label: &str, action: Action) {
        self.hits.push(Hit {
            rect,
            action,
            label: Some(label.into()),
        });
    }

    pub(super) fn button(&mut self, rect: Rect, label: &str, action: Action, active: bool) {
        let color = if active { ACCENT } else { LABEL };
        let fill = if active { Color::rgb(57, 44, 43) } else { CARD };
        let outline = if active {
            Color::rgb(138, 97, 79)
        } else {
            RULE
        };
        self.paint.rounded(rect, 6., fill, Some(outline));
        self.paint.centered(label, rect, 12.5, 0.23, color);
        self.control(rect, label, action);
    }

    pub(super) fn link(&mut self, rect: Rect, label: &str, action: Action) {
        self.paint
            .title(label, rect.x() + 3., rect.y() + 5., 12., 0.23, ACCENT);
        self.control(rect, label, action);
    }

    pub(super) fn layer(
        &mut self,
        rect: Rect,
        label: &str,
        mark: Color,
        shown: bool,
        action: Action,
    ) {
        if shown {
            self.paint.rounded(rect, 5., CARD, None);
            self.paint.rounded(
                Rect::new(rect.x() + 1., rect.y() + 5., 2., 19.),
                1.,
                mark,
                None,
            );
        }
        let x = rect.x() + 12.;
        let y = rect.y() + 8.;
        self.paint.rounded(
            Rect::new(x, y, 13., 13.),
            3.,
            if shown { mark } else { PANEL },
            Some(if shown { mark } else { QUIET }),
        );
        if shown {
            self.paint.path(
                [
                    Some(Point {
                        x: x + 3.,
                        y: y + 7.,
                    }),
                    Some(Point {
                        x: x + 6.,
                        y: y + 10.,
                    }),
                    Some(Point {
                        x: x + 10.5,
                        y: y + 3.5,
                    }),
                ],
                CHROME,
                1.4,
            );
        }
        self.paint.title(
            label,
            x + 24.,
            rect.y() + 7.,
            12.5,
            0.13,
            if shown { LABEL } else { MUTED },
        );
        let state = if shown { "visible" } else { "hidden" };
        self.control(rect, &format!("{label}, {state}"), action);
    }

    fn text(&self, label: &str, x: f64, y: f64, w: f64, h: f64) {
        self.paint
            .wrap(label, Rect::new(x, y, w, h), 13., 0., MUTED);
    }

    pub(super) fn heading(&self, label: &str, x: f64, y: f64) {
        self.paint.title(label, x, y, 11., 0.37, QUIET);
    }

    fn rule(&self, rect: Rect, y: f64) {
        self.paint.line(
            Point { x: rect.x(), y },
            Point { x: rect.right(), y },
            RULE,
            1.,
        );
    }
}

pub fn draw(state: &mut State, p: &Painter, bounds: Rect) {
    state.bounds = bounds;
    let layout = Layout::for_state(state, bounds);
    let mut ui = Ui {
        paint: p,
        hits: Vec::with_capacity(48),
    };
    p.fill(bounds, CHROME);
    p.fill(layout.left, PANEL);
    p.fill(layout.right, PANEL);
    p.fill(layout.middle, SPACE);
    match state.mode {
        Mode::Atlas => atlas(&mut ui, state, &layout),
        Mode::Simulation => simulation(&mut ui, state, &layout),
        Mode::Crystals => crystals(&mut ui, state, &layout),
        Mode::Guide => guide(&mut ui, state, &layout),
    }
    for x in [layout.left.right(), layout.right.x()] {
        p.line(
            Point {
                x,
                y: layout.head.bottom(),
            },
            Point {
                x,
                y: layout.foot.y(),
            },
            RULE,
            1.,
        );
    }
    header(&mut ui, state, &layout);
    footer(&ui, state, &layout);
    if state.study.open
        && let Some(hit) = ui
            .hits
            .iter()
            .find(|hit| Some(hit.action) == state.study.focus)
    {
        let rect = hit.rect.inset(1.);
        p.path(
            [
                Some(Point {
                    x: rect.x(),
                    y: rect.y(),
                }),
                Some(Point {
                    x: rect.right(),
                    y: rect.y(),
                }),
                Some(Point {
                    x: rect.right(),
                    y: rect.bottom(),
                }),
                Some(Point {
                    x: rect.x(),
                    y: rect.bottom(),
                }),
                Some(Point {
                    x: rect.x(),
                    y: rect.y(),
                }),
            ],
            TEAL,
            2.,
        );
    }
    state.hits = ui.hits;
}

fn header(ui: &mut Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let top = layout.head;
    let logo = Point { x: 32., y: 31. };
    p.rounded(
        Rect::new(18., 17., 28., 28.),
        7.,
        Color::rgb(13, 35, 67),
        None,
    );
    for (radius, start, end, color) in [
        (9.2, -27.0, 298.0, Color::rgb(157, 216, 197)),
        (5.9, 2.0, 298.0, Color::rgb(99, 170, 157)),
    ] {
        let point = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Point {
                x: logo.x + radius * cos,
                y: logo.y + radius * sin,
            }
        };
        p.path(
            (0..=25).map(|i| Some(point(start + (end - start) * f64::from(i) / 25.0))),
            color,
            2.0,
        );
        p.circle(point(start), 1.0, color, None);
        p.circle(point(end), 1.0, color, None);
    }
    p.circle(
        Point { x: 36.5, y: 25.5 },
        1.2,
        Color::rgb(217, 136, 48),
        None,
    );
    p.title("Palikoi", 54., 13., 24., 0.4, LABEL);
    if state.mode == Mode::Atlas {
        let count = state
            .datasets
            .iter()
            .filter(|item| item.pack.body == state.body)
            .count();
        let title = if count == 0 {
            "Data sources".into()
        } else {
            format!("Data sources · {count}")
        };
        ui.button(
            Rect::new(174., 15., 115., 32.),
            &title,
            Action::OfflineLayers,
            false,
        );
    }
    let group_width = 411.;
    let start = (top.w() - group_width) * 0.5;
    p.rounded(
        Rect::new(start, 13., group_width, 35.),
        7.,
        SPACE,
        Some(RULE),
    );
    let mut x = start + 5.;
    for (label, action, chosen, width) in [
        (
            "Atlas",
            Action::Mode(Mode::Atlas),
            state.mode == Mode::Atlas && !state.study.open,
            70.,
        ),
        ("Study", Action::StudyWorkspace, state.study.open, 71.),
        (
            "Simulation",
            Action::Mode(Mode::Simulation),
            state.mode == Mode::Simulation,
            96.,
        ),
        (
            "Crystals",
            Action::Mode(Mode::Crystals),
            state.mode == Mode::Crystals,
            86.,
        ),
        (
            "Guide",
            Action::Mode(Mode::Guide),
            state.mode == Mode::Guide,
            78.,
        ),
    ] {
        let rect = Rect::new(x, 16., width, 29.);
        if chosen {
            p.rounded(rect, 5., Color::rgb(61, 47, 46), None);
        }
        p.centered(label, rect, 13., 0.27, if chosen { ACCENT } else { MUTED });
        ui.control(rect, label, action);
        x += width;
    }
    ui.button(
        Rect::new(top.right() - 185., 14., 76., 34.),
        "Import",
        Action::Import,
        false,
    );
    ui.button(
        Rect::new(top.right() - 99., 14., 81., 34.),
        "Export",
        if state.study.open {
            Action::Study(study_view::Action::Export)
        } else {
            Action::Export
        },
        false,
    );
    ui.rule(top, top.bottom() - 0.5);
}

fn footer(ui: &Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let foot = layout.foot;
    ui.rule(foot, foot.y() + 0.5);
    p.circle(
        Point {
            x: 21.,
            y: foot.y() + 20.,
        },
        3.5,
        TEAL,
        None,
    );
    let workspace = if state.uses_online_imagery() && state.online_imagery.frame.is_some() {
        "Online imagery"
    } else {
        "Offline workspace"
    };
    p.title(workspace, 32., foot.y() + 11., 12., 0.2, MUTED);
    let right = format!("v{}", env!("CARGO_PKG_VERSION"));
    p.title(&right, foot.right() - 111., foot.y() + 12., 11., 0.1, QUIET);
    let status = if !state.status.is_empty() {
        state.status.clone()
    } else {
        match state.mode {
            Mode::Atlas if state.plate_view && state.plate_model().is_some() => {
                "Drag to rotate  ·  Scroll to zoom  ·  Choose a geological age".into()
            }
            Mode::Atlas => "Drag to rotate  ·  Scroll to zoom  ·  Click to inspect".into(),
            Mode::Simulation => {
                "Space to play  ·  Drag along the timeline to inspect a time step".into()
            }
            Mode::Crystals => "Drag to orbit  ·  Scroll to zoom  ·  0 to reset".into(),
            Mode::Guide => "1 Atlas  ·  2 Simulation  ·  3 Crystals  ·  4 Guide".into(),
        }
    };
    p.clip(Rect::new(172., foot.y(), foot.w() - 291., foot.h()), || {
        p.centered(
            &status,
            Rect::new(172., foot.y(), foot.w() - 291., foot.h()),
            12.,
            0.,
            if state.status.is_empty() {
                QUIET
            } else {
                ACCENT
            },
        );
    });
}

fn atlas(ui: &mut Ui, state: &mut State, layout: &Layout) {
    if state.study.open {
        study_view::refresh(state);
        if state.study.section {
            study_view::draw_section(ui, state, layout.middle);
            study_view::panes(ui, state, layout);
            return;
        }
    }
    state.update_plate_frame();
    if let Some(image) = state.atlas_image(layout.middle) {
        ui.paint.raster(image, layout.middle);
    }
    let p = ui.paint;
    let map = state.atlas_projection(layout.middle);
    let mut note_hits = Vec::new();
    p.clip(layout.middle, || {
        if !state.plate_view {
            let dragging = state.drag.is_some_and(|drag| drag.moved);
            for layer in state.active_layers() {
                if let Dataset::Vector(vector) = &layer.dataset {
                    pack_view::draw(p, map, state.camera, layout.middle, vector, dragging);
                }
            }
        }
        if state.uses_local_site_map() {
            site_graticule(p, map, state.camera, layout.middle);
        } else if state.layer(Layer::Grid) {
            let grid = Color(165, 194, 225, 94);
            for latitude in (-60..=60).step_by(30) {
                p.path(
                    (-180..=180).step_by(3).map(|longitude| {
                        map.project(Vec3::from_geo(f64::from(latitude), f64::from(longitude)))
                    }),
                    grid,
                    0.7,
                );
            }
            for longitude in (-180..180).step_by(30) {
                p.path(
                    (-90..=90).step_by(2).map(|latitude| {
                        map.project(Vec3::from_geo(f64::from(latitude), f64::from(longitude)))
                    }),
                    grid,
                    0.7,
                );
            }
        }
        if state.body == Body::Earth && state.layer(Layer::Boundaries) && !state.plate_view {
            for line in &state.boundaries {
                p.path(
                    line.iter().map(|&v| map.project(v)),
                    Color(239, 152, 123, 215),
                    1.13,
                );
            }
        }
        if state.body == Body::Moon && state.layer(Layer::Structures) {
            for line in &state.lunar_structures {
                p.path(
                    line.iter().map(|&v| map.project(v)),
                    Color(149, 222, 214, 178),
                    0.85,
                );
            }
        }
        if state.body == Body::Earth && state.layer(Layer::Earthquakes) && !state.plate_view {
            for quake in &state.earthquakes {
                if let Some(position) = map.project(quake.position)
                    && layout.middle.contains(position)
                {
                    p.circle(
                        position,
                        0.8 + (quake.magnitude - 5.).max(0.) * 0.72,
                        Color(240, 201, 126, 168),
                        None,
                    );
                }
            }
        }
        if !state.plate_view {
            for (_, site, position) in state.catalog_points(layout.middle) {
                let radius = if site.user { 2.8 } else { 1.3 };
                p.circle(
                    position,
                    radius,
                    if site.user {
                        TEAL
                    } else {
                        Color(213, 225, 233, 144)
                    },
                    None,
                );
            }
            if state.layer(Layer::Notes) {
                for (index, note) in FIELD_NOTES
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.body == state.body)
                {
                    if let Some(position) =
                        map.project(Vec3::from_geo(note.latitude, note.longitude))
                        && layout.middle.contains(position)
                    {
                        p.circle(position, 4.2, CHROME, Some(ACCENT));
                        p.circle(position, 1.4, ACCENT, None);
                        note_hits.push((
                            Rect::new(position.x - 7., position.y - 7., 14., 14.),
                            Action::Note(index),
                        ));
                    }
                }
            }
            let selected = match state.selection {
                Selection::Site(_) => state
                    .selection_site()
                    .map(|site| (site.point(), Some(site.name.as_str()))),
                Selection::Note(index) => {
                    let n = &FIELD_NOTES[index];
                    Some((Vec3::from_geo(n.latitude, n.longitude), Some(n.title)))
                }
                Selection::Point(lat, lon) => Some((
                    Vec3::from_geo(lat, lon),
                    (state.study.open)
                        .then(|| study_view::map_label(state))
                        .flatten()
                        .or_else(|| {
                            state
                                .selected_date()
                                .map(|(_, sample)| sample.sample_id.as_str())
                        }),
                )),
                Selection::Date(date) => Some((
                    Vec3::from_geo(date.site.lat, date.site.lon),
                    state
                        .selected_date()
                        .map(|(_, sample)| sample.sample_id.as_str()),
                )),
            };
            if let Some((v, name)) = selected
                && let Some(position) = map.project(v)
                && layout.middle.contains(position)
            {
                p.circle(position, 7.2, Color(23, 32, 43, 190), Some(ACCENT));
                p.circle(position, 2.3, ACCENT, None);
                if let Some(name) = name {
                    let label_w = (name.chars().count() as f64 * 6.8 + 25.).clamp(54., 212.);
                    let x = (position.x + 11.).min(layout.middle.right() - label_w - 7.);
                    let rect = Rect::new(x, position.y - 13., label_w, 26.);
                    p.rounded(
                        rect,
                        5.,
                        Color(19, 28, 40, 235),
                        Some(Color(148, 102, 81, 183)),
                    );
                    p.clip(rect, || p.centered(name, rect, 12., 0.25, LABEL));
                }
            }
        } else if let Some(frame) = &state.plate_frame {
            if let Ok(snapshot) = &frame.snapshot {
                for (category, _, color, width) in PLATE_STYLES {
                    if !state.plate_boundaries[category as usize] {
                        continue;
                    }
                    for segment in snapshot.segments.iter().filter(|segment| {
                        PlateBoundary::from_feature(&segment.feature_type) == category
                    }) {
                        let start = std::iter::once(map.project(segment.points[0]));
                        let arcs = segment.points.windows(2).flat_map(|points| {
                            let (a, b) = (points[0], points[1]);
                            let steps =
                                ((a - b).norm() * map.radius / 14.0).ceil().clamp(1.0, 90.0) as u32;
                            (1..=steps).map(move |i| {
                                let point = if i == steps {
                                    b
                                } else {
                                    crate::geometry::slerp(a, b, f64::from(i) / f64::from(steps))
                                };
                                map.project(point)
                            })
                        });
                        p.path(start.chain(arcs), color, width);
                    }
                }
            }
        } else {
            for track in &state.tracks {
                let segments = (0..=60).map(|i| map.project(track.at(f64::from(i) * 2.)));
                p.path(segments, Color(121, 215, 200, 188), 1.7);
                if let Some(position) = map.project(track.at(state.plate_age)) {
                    p.circle(position, 6., CHROME, Some(TEAL));
                    p.circle(position, 2.4, TEAL, None);
                    p.title(
                        &track.name,
                        position.x + 12.,
                        position.y - 8.,
                        13.,
                        0.4,
                        LABEL,
                    );
                }
            }
        }
    });
    for (rect, action) in note_hits {
        ui.click(rect, action);
    }
    if state.study.open {
        study_view::map_tools(ui, state, layout.middle);
        study_view::panes(ui, state, layout);
        return;
    }
    let records = if state.plate_view || state.selected_study().is_some() {
        Vec::new()
    } else {
        super::discipline_view::records(state)
    };
    atlas_tools(ui, state, layout.middle, &records);
    layers(ui, state, layout.left);
    inspector(ui, state, layout.right, &records);
}

fn atlas_tools(ui: &mut Ui, state: &State, middle: Rect, records: &[Value]) {
    let p = ui.paint;
    let x = middle.x() + 19.;
    let y = middle.y() + 18.;
    let imagery = state
        .online_imagery
        .frame
        .as_ref()
        .filter(|_| state.uses_online_imagery());
    if imagery.is_some() || state.uses_local_site_map() {
        let panel = Rect::new(x - 8.0, y - 5.0, (middle.w() - 210.0).min(382.0), 75.0);
        p.rounded(panel, 5.0, Color(21, 30, 43, 234), Some(RULE));
    }
    p.title(state.body.name(), x, y, 15., 0.3, LABEL);
    let overview_credit = match (
        state.plate_view && state.plate_model().is_some(),
        state.theme,
    ) {
        (true, _) => "Reconstructed plate boundaries",
        (false, Theme::Imagery) => state.surface_credit(),
        (false, Theme::Relief) => "NASA / GEBCO · land elevation display",
        (false, Theme::Bathymetry) => "NASA / GEBCO · seafloor depth display",
        (false, Theme::Geology) => state.body.geologic_credit(),
        (false, Theme::Macrostrat) => "Macrostrat · geologic map tiles",
        (false, Theme::Aster(_)) => "Australian ASTER · spectral indicators",
        (false, Theme::User) => "Locally imported imagery",
        (false, Theme::Blank) => "Reference sphere",
    };
    if let Some(imagery) = imagery {
        let source = imagery.provider();
        let credit = Rect::new(x - 3.0, y + 19.0, (middle.w() - 204.0).min(373.0), 22.0);
        ui.link(credit, source.name(), Action::Source(source.source()));
        let attribution = match source {
            super::atlas_imagery::Provider::Macrostrat => format!(
                "{} · {:.2} m/tile pixel here",
                source.credit(),
                imagery.web_mercator_sampling_m(state.camera.latitude)
            ),
            super::atlas_imagery::Provider::Aster(product) => format!(
                "GA / CSIRO · {} m input bands · 1″ product grid",
                product.band_sampling_m()
            ),
            _ if imagery.partial() => format!("{} · partial tile coverage", source.credit()),
            _ => source.credit().to_owned(),
        };
        p.wrap(
            &attribution,
            Rect::new(x, y + 43.0, credit.w() - 12.0, 26.0),
            10.5,
            0.0,
            LABEL,
        );
    } else {
        let background = if state.uses_local_site_map() {
            "Local map · coordinates and installed layers"
        } else {
            overview_credit
        };
        p.title(background, x, y + 24.0, 11.5, 0.0, QUIET);
        if state.uses_local_site_map()
            || (state.uses_online_imagery() && state.online_imagery.wants_detail())
        {
            let label = if state.online_imagery.loading() {
                "Loading higher-resolution imagery…"
            } else if !state.online_imagery.enabled {
                "Online imagery off"
            } else if state.uses_local_site_map() {
                "Imagery unavailable at this location"
            } else {
                "Using bundled imagery"
            };
            p.title(label, x, y + 44.0, 11.0, 0.0, LABEL);
        }
    }
    if state.uses_online_imagery() {
        let enabled = state.online_imagery.enabled;
        ui.button(
            Rect::new(middle.right() - 208.0, y + 3.0, 135.0, 29.0),
            if enabled {
                "Online imagery"
            } else {
                "Offline imagery"
            },
            Action::OnlineImagery,
            enabled,
        );
        if state.camera.zoom >= 4.0 {
            atlas_scale(p, state, middle);
        }
    }
    let center = Point {
        x: middle.right() - 37.,
        y: y + 19.,
    };
    p.circle(center, 16., CHROME, Some(RULE));
    p.centered(
        "N",
        Rect::new(center.x - 11., center.y - 12., 22., 24.),
        11.,
        0.3,
        ACCENT,
    );
    let right = middle.right() - 48.;
    for (index, (label, action)) in [
        ("+", Action::Zoom(1.27)),
        ("−", Action::Zoom(1. / 1.27)),
        ("↺", Action::Reset),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            Rect::new(right, middle.bottom() - 131. + index as f64 * 34., 30., 30.),
            label,
            action,
            false,
        );
    }
    if state.plate_view {
        let box_w = (middle.w() - 89.).max(250.);
        let box_rect = Rect::new(x, middle.bottom() - 109., box_w, 84.);
        p.rounded(box_rect, 7., CHROME, Some(RULE));
        let label = if state.plate_playback {
            "Pause"
        } else {
            "Play"
        };
        ui.button(
            Rect::new(x + 10., box_rect.y() + 10., 52., 26.),
            label,
            Action::PlatePlay,
            state.plate_playback,
        );
        let age = state.plate_display_age();
        let (first, last) = state.plate_limits();
        let chart = crate::timescale::chart();
        let epoch = chart.context(age).last().map(|unit| unit.name.as_str());
        let age_label = if state.plate_model().is_some() {
            format!("{age:.0} Ma")
        } else {
            format!("{age:.1} Ma")
        };
        let title = Rect::new(x + 69., box_rect.y() + 10., 79., 26.);
        ui.button(title, &age_label, Action::PlateAge, false);
        if let Some(name) = epoch {
            let period = Rect::new(
                title.right() + 10.,
                title.y() + 3.,
                (box_w - 244.).max(0.0),
                23.,
            );
            p.clip(period, || {
                p.title(name, period.x(), period.y(), 13., 0.43, TEAL)
            });
        }
        p.title(
            &format!("ICS {}", chart.edition()),
            box_rect.right() - 78.,
            title.y() + 2.,
            9.5,
            0.18,
            QUIET,
        );
        let track = Rect::new(x + 40., box_rect.y() + 39., box_w - 99., 16.);
        super::geological_time::ribbon(p, track, first, last, crate::timescale::Rank::Period);
        ui.click(track, Action::Scrub);
        p.title(
            &format!("{first:.0}"),
            x + 13.,
            box_rect.y() + 65.,
            10.,
            0.,
            QUIET,
        );
        p.title(
            &format!("{last:.0} Ma"),
            box_rect.right() - 46.,
            box_rect.y() + 65.,
            10.,
            0.,
            QUIET,
        );
        slider(
            ui,
            Rect::new(track.x(), box_rect.y() + 60., track.w(), 23.),
            (age - first) / (last - first),
        );
    } else {
        let has_dates = state.dated_samples().next().is_some();
        if let Some((_, sample)) = state.selected_date() {
            super::geological_time::specimen(
                p,
                Rect::new(x, middle.bottom() - 138.0, middle.w() - 82.0, 100.0),
                sample,
            );
        } else if let [record] = records
            && let Some((older, younger)) = super::discipline_view::ages(record)
            && middle.w() > 280.0
        {
            super::geological_time::source_range(
                p,
                Rect::new(x, middle.bottom() - 132.0, middle.w() - 82.0, 94.0),
                older,
                younger,
            );
        }
        if has_dates {
            ui.button(
                Rect::new(x, middle.bottom() - 32.0, 140.0, 24.0),
                "Dated specimens…",
                Action::DatedSamples,
                false,
            );
        } else {
            p.title(
                &format!(
                    "{:.2}°{}  ·  {:.2}°{}",
                    state.camera.latitude.abs(),
                    if state.camera.latitude < 0. { "S" } else { "N" },
                    state.camera.longitude.abs(),
                    if state.camera.longitude < 0. {
                        "W"
                    } else {
                        "E"
                    },
                ),
                x,
                middle.bottom() - 34.,
                11.5,
                0.1,
                QUIET,
            );
        }
        if state
            .active_layers()
            .any(|layer| layer.license.starts_with("©swisstopo"))
        {
            p.title(
                "©swisstopo",
                if has_dates { x + 151.0 } else { x },
                middle.bottom() - 18.,
                10.5,
                0.2,
                QUIET,
            );
        }
    }
}

pub(super) fn atlas_scale(paint: &Painter, state: &State, middle: Rect) {
    let radius = Projection::new(state.camera, middle).radius;
    let body_radius_m = state.body.map_radius_m();
    let available_m = body_radius_m * (99.0 / radius).min(1.0).asin();
    let order = 10.0_f64.powf(available_m.log10().floor());
    let metres = [5.0, 2.0, 1.0]
        .into_iter()
        .find(|value| value * order <= available_m)
        .unwrap_or(1.0)
        * order;
    let width = radius * (metres / body_radius_m).sin();
    let x = middle.right() - 70.0 - width;
    let y = middle.y() + 77.0;
    let label = if metres >= 1000.0 {
        format!("{} km", metres / 1000.0)
    } else {
        format!("{metres} m")
    };
    paint.rounded(
        Rect::new(x - 8.0, y - 18.0, width + 16.0, 32.0),
        4.0,
        CHROME,
        None,
    );
    paint.centered(
        &label,
        Rect::new(x - 7.0, y - 17.0, width + 14.0, 19.0),
        10.0,
        0.22,
        LABEL,
    );
    paint.line(
        Point { x, y: y + 5.0 },
        Point {
            x: x + width,
            y: y + 5.0,
        },
        LABEL,
        1.1,
    );
    for end in [x, x + width] {
        paint.line(
            Point { x: end, y: y + 1.0 },
            Point { x: end, y: y + 8.0 },
            LABEL,
            1.1,
        );
    }
}

fn site_graticule(paint: &Painter, map: Projection, camera: crate::geometry::Camera, area: Rect) {
    let step = |target: f64| {
        let basis = 10.0_f64.powf(target.log10().floor());
        [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .map(|value| value * basis)
            .find(|value| *value >= target)
            .unwrap_or(basis)
    };
    let latitude_step = step((95.0 / map.radius).to_degrees());
    let cos_latitude = camera.latitude.to_radians().cos().max(0.07);
    let longitude_step = step((95.0 / (map.radius * cos_latitude)).to_degrees());
    let latitude_lines = (area.h() / 190.0).ceil() as i32 + 2;
    let longitude_lines = (area.w() / 190.0).ceil() as i32 + 2;
    let origin_lat = (camera.latitude / latitude_step).round() * latitude_step;
    let origin_lon = (camera.longitude / longitude_step).round() * longitude_step;
    let color = Color(101, 132, 156, 110);
    for i in -latitude_lines..=latitude_lines {
        let lat = origin_lat + f64::from(i) * latitude_step;
        if !(-90.0..=90.0).contains(&lat) {
            continue;
        }
        paint.path(
            (-longitude_lines..=longitude_lines).map(|j| {
                map.project(Vec3::from_geo(
                    lat,
                    origin_lon + f64::from(j) * longitude_step,
                ))
            }),
            color,
            0.65,
        );
    }
    for i in -longitude_lines..=longitude_lines {
        let lon = origin_lon + f64::from(i) * longitude_step;
        paint.path(
            (-latitude_lines..=latitude_lines).map(|j| {
                let lat = origin_lat + f64::from(j) * latitude_step;
                map.project(Vec3::from_geo(lat.clamp(-90.0, 90.0), lon))
            }),
            color,
            0.65,
        );
    }
}

fn layers(ui: &mut Ui, state: &State, side: Rect) {
    let x = side.x() + 16.;
    let w = side.w() - 32.;
    let mut y = side.y() + 20.;
    ui.heading("BODY", x, y);
    y += 23.;
    let width = (w - 9.) / 4.;
    for (index, body) in Body::ALL.into_iter().enumerate() {
        ui.button(
            Rect::new(
                x + (index % 4) as f64 * (width + 3.),
                y + (index / 4) as f64 * 33.,
                width,
                29.,
            ),
            body.name(),
            Action::Body(body),
            state.body == body,
        );
    }
    y += 81.;
    ui.heading("MAP LAYERS", x, y);
    y += 20.;
    let reconstruction = state.plate_view && state.plate_model().is_some();
    let mut rows = Vec::new();
    if !reconstruction {
        rows.push((
            "Surface imagery",
            Color::rgb(135, 173, 218),
            matches!(state.theme, Theme::Imagery | Theme::Geology),
            Action::Theme(Theme::Imagery),
        ));
    }
    if reconstruction {
        rows.push(("Plate reconstruction", TEAL, true, Action::Plate));
    } else if state.body == Body::Earth {
        rows.extend([
            (
                "Macrostrat map tiles",
                Color::rgb(233, 166, 128),
                state.theme == Theme::Macrostrat,
                Action::Theme(Theme::Macrostrat),
            ),
            (
                "Australian ASTER…",
                Color::rgb(164, 203, 124),
                matches!(state.theme, Theme::Aster(_)),
                Action::Aster,
            ),
            (
                "Plate boundaries",
                RUST,
                state.layer(Layer::Boundaries),
                Action::Layer(Layer::Boundaries),
            ),
            (
                "Surface lithology",
                Color::rgb(174, 147, 194),
                state.layer(Layer::Lithology),
                Action::Layer(Layer::Lithology),
            ),
            (
                "Land elevation",
                Color::rgb(152, 173, 157),
                state.theme == Theme::Relief,
                Action::Theme(Theme::Relief),
            ),
            (
                "Ocean bathymetry",
                Color::rgb(130, 173, 216),
                state.theme == Theme::Bathymetry,
                Action::Theme(Theme::Bathymetry),
            ),
            (
                "Earthquakes · 2025",
                ACCENT,
                state.layer(Layer::Earthquakes),
                Action::Layer(Layer::Earthquakes),
            ),
            (
                "Volcanic catalog",
                TEAL,
                state.layer(Layer::Catalog),
                Action::Layer(Layer::Catalog),
            ),
            (
                if state.plate_model().is_some() {
                    "Plate reconstruction"
                } else {
                    "Plate motion tracks"
                },
                TEAL,
                state.plate_view,
                Action::Plate,
            ),
        ]);
    } else {
        if state.body.geology().is_some() {
            rows.push((
                "Geologic units",
                Color::rgb(174, 147, 194),
                state.theme == Theme::Geology,
                Action::Theme(Theme::Geology),
            ));
        }
        if state.body == Body::Moon {
            rows.push((
                "Mapped structures",
                RUST,
                state.layer(Layer::Structures),
                Action::Layer(Layer::Structures),
            ));
        }
        rows.push((
            "Named features",
            TEAL,
            state.layer(Layer::Catalog),
            Action::Layer(Layer::Catalog),
        ));
    }
    if !reconstruction && FIELD_NOTES.iter().any(|note| note.body == state.body) {
        rows.push((
            "Field notes",
            ACCENT,
            state.layer(Layer::Notes),
            Action::Layer(Layer::Notes),
        ));
    }
    rows.push((
        "Coordinate grid",
        QUIET,
        state.layer(Layer::Grid),
        Action::Layer(Layer::Grid),
    ));
    if !reconstruction && state.custom.iter().any(|(body, _, _)| *body == state.body) {
        rows.push((
            "Imported imagery",
            TEAL,
            state.theme == Theme::User,
            Action::Theme(Theme::User),
        ));
    }
    let navigation_height = if reconstruction { 94.0 } else { 131.0 };
    let row_height =
        ((side.bottom() - y - navigation_height) / rows.len() as f64).clamp(20.0, 31.0);
    for (label, mark, shown, action) in rows {
        ui.layer(
            Rect::new(x, y, w, row_height - 2.0),
            label,
            mark,
            shown,
            action,
        );
        y += row_height;
    }
    y += 13.;
    ui.rule(Rect::new(x, y, w, 1.), y);
    y += 17.;
    ui.heading("NAVIGATE", x, y);
    y += 22.;
    if !reconstruction {
        ui.button(
            Rect::new(x, y, w, 29.),
            "Find a place",
            Action::Search,
            false,
        );
        y += 37.;
    }
    ui.button(
        Rect::new(x, y, w, 29.),
        "Go to coordinates",
        Action::Locate,
        false,
    );
    y += 43.;
    if !reconstruction && y + 48. < side.bottom() {
        for (index, note) in FIELD_NOTES
            .iter()
            .enumerate()
            .filter(|(_, n)| n.body == state.body)
        {
            ui.link(Rect::new(x, y, w, 26.), note.title, Action::Note(index));
            y += 28.;
        }
    }
    if y + 29. < side.bottom() {
        ui.link(
            Rect::new(x, side.bottom() - 36., w, 25.),
            "Coverage and credits ↗",
            Action::Guide(1),
        );
    }
}

fn inspector(ui: &mut Ui, state: &State, side: Rect, research: &[Value]) {
    let p = ui.paint;
    let x = side.x() + 18.;
    let w = side.w() - 36.;
    let mut y = side.y() + 23.;
    if state.plate_view {
        ui.heading("RECONSTRUCTION", x, y);
        if let Some(pack) = state.plate_pack() {
            p.title("Plate tectonics", x, y + 25., 24., 0.35, LABEL);
            ui.text(&pack.title, x, y + 64., w, 32.);
            if let Some(model) = &pack.plate_model
                && let Some(frame) = model.metadata().get("frame").and_then(Value::text)
            {
                ui.text(frame, x, y + 94., w, 45.);
            }
            match state.plate_frame.as_ref().map(|frame| &frame.snapshot) {
                Some(Ok(snapshot)) => {
                    ui.rule(side, y + 148.);
                    ui.heading("RESOLVED GEOMETRY", x, y + 164.);
                    ui.text(
                        &format!(
                            "{} plates · {} deforming networks\n{} boundary segments",
                            snapshot.plated_surfaces, snapshot.networks, snapshot.boundary_segments
                        ),
                        x,
                        y + 187.,
                        w,
                        46.,
                    );
                    for (index, (kind, label, color, _)) in PLATE_STYLES.into_iter().enumerate() {
                        ui.layer(
                            Rect::new(x, y + 238. + index as f64 * 31., w, 29.),
                            label,
                            color,
                            state.plate_boundaries[kind as usize],
                            Action::PlateBoundary(kind),
                        );
                    }
                }
                Some(Err(error)) => ui.text(error, x, y + 166., w, 145.),
                None => {}
            }
            ui.rule(side, y + 347.);
            ui.link(
                Rect::new(x, y + 362., w, 28.),
                "Model data and citation ↗",
                Action::PlateDataset,
            );
            ui.button(
                Rect::new(x, y + 399., w, 28.),
                "Frame provenance…",
                Action::PlateRecords,
                false,
            );
            if state
                .datasets
                .iter()
                .filter(|entry| entry.pack.plate_model.is_some())
                .count()
                > 1
            {
                ui.button(
                    Rect::new(x, y + 437., w, 28.),
                    "Choose plate model…",
                    Action::PlateSource,
                    false,
                );
            }
            return;
        }
        p.title("Plate motion", x, y + 25., 24., 0.35, LABEL);
        ui.text(
            "Follow two cratonic reference points in the GPlates ZAHIROVIC2022 reconstruction.",
            x,
            y + 70.,
            w,
            70.,
        );
        ui.text("The present-day surface imagery stays fixed as geographic context. The track colors and markers represent reconstructed positions.", x, y + 136., w, 95.);
        ui.text(data::TRACK_CREDIT, x, y + 241., w, 50.);
        ui.link(
            Rect::new(x, y + 282., w, 29.),
            "Reconstruction methods ↗",
            Action::Guide(2),
        );
        return;
    }
    if let Some((layer, sample)) = state.selected_date() {
        ui.heading("DATED SPECIMEN", x, y);
        p.title(&sample.sample_id, x, y + 24.0, 24.0, 0.35, LABEL);
        p.title(
            &format!(
                "{:.6}° latitude · {:.6}° east",
                sample.site.lat, sample.site.lon
            ),
            x,
            y + 64.0,
            11.5,
            0.0,
            ACCENT,
        );
        p.title(&sample.age_label(), x, y + 92.0, 17.0, 0.25, LABEL);
        ui.text(
            &format!("{} · {}", sample.method, sample.material),
            x,
            y + 120.0,
            w,
            32.0,
        );
        let context = crate::timescale::chart().context(sample.age_ma);
        if let Some(unit) = context.last() {
            ui.text(
                &format!("{} at the reported age", unit.name),
                x,
                y + 153.0,
                w,
                36.0,
            );
        }
        ui.rule(side, y + 193.0);
        ui.heading("RECORD SOURCE", x, y + 207.0);
        ui.text(
            sample.citation.as_deref().unwrap_or(&layer.source),
            x,
            y + 230.0,
            w,
            72.0,
        );
        ui.link(
            Rect::new(x - 2.0, y + 306.0, w, 27.0),
            "Offline source records ↗",
            Action::DatedRecord,
        );
        return;
    }
    if !research.is_empty() {
        ui.heading("MAPPED RESEARCH RECORDS", x, y);
        let title = if research.len() == 1 {
            super::discipline_view::label(&research[0])
        } else {
            format!("{} source records near the selection", research.len())
        };
        p.wrap(&title, Rect::new(x, y + 25.0, w, 57.0), 19.0, 0.35, LABEL);
        if let [record] = research {
            ui.text(
                &super::discipline_view::summary(record),
                x,
                y + 88.0,
                w,
                66.0,
            );
        }
        ui.link(
            Rect::new(x - 2.0, y + 161.0, w, 27.0),
            "Inspect source records…",
            Action::DisciplineRecords,
        );
        if let Selection::Point(lat, lon) = state.selection {
            ui.link(
                Rect::new(x - 2.0, y + 194.0, w, 27.0),
                "All offline records ↗",
                Action::PackRecords(lat, lon),
            );
        }
        return;
    }
    let study = state.selected_study();
    let (name, lat, lon, credit, detail, citation, kind) = match state.selection {
        Selection::Site(_) => match state.selection_site() {
            Some(site) => (
                site.name.as_str(),
                site.latitude,
                site.longitude,
                site.source.as_str(),
                site.kind.as_str(),
                None,
                if site.user {
                    "IMPORTED SAMPLE"
                } else {
                    "CATALOGUE POINT"
                },
            ),
            None => (
                "Selected point",
                0.,
                0.,
                "Atlas locator",
                "",
                None,
                "MAP POSITION",
            ),
        },
        Selection::Note(index) => {
            let note = &FIELD_NOTES[index];
            (
                note.title,
                note.latitude,
                note.longitude,
                note.credit,
                note.detail,
                Some(note.url),
                "FIELD NOTE",
            )
        }
        Selection::Point(lat, lon) if let Some(study) = study => (
            study.name.as_str(),
            lat,
            lon,
            study.credit.as_str(),
            "",
            None,
            "MAPPED STUDY SITE",
        ),
        Selection::Point(lat, lon) => (
            "Selected point",
            lat,
            lon,
            "Atlas locator",
            "",
            None,
            "MAP POSITION",
        ),
        Selection::Date(_) => unreachable!("dated specimens use their own inspector"),
    };
    ui.heading(kind, x, y);
    y += 23.;
    if study.is_some() {
        p.wrap(name, Rect::new(x, y, w, 58.), 21., 0.37, LABEL);
        y += 58.;
    } else {
        p.clip(Rect::new(x, y, w, 35.), || {
            p.title(name, x, y, 23., 0.37, LABEL)
        });
        y += 42.;
    }
    p.title(
        &format!(
            "{:.4}°{}   {:.4}°{}",
            lat.abs(),
            if lat < 0. { "S" } else { "N" },
            lon.abs(),
            if lon < 0. { "W" } else { "E" }
        ),
        x,
        y,
        12.5,
        0.14,
        ACCENT,
    );
    y += 33.;
    if !detail.is_empty() {
        let h = if citation.is_some() { 106. } else { 28. };
        ui.text(detail, x, y, w, h);
        y += h + 8.;
    }
    ui.rule(Rect::new(x, y, w, 1.), y);
    y += 16.;
    ui.heading("LAYER AT THIS COORDINATE", x, y);
    y += 23.;
    let offline = state
        .active_layers()
        .filter_map(|layer| {
            let value = layer.at(lat, lon)?;
            let (priority, record) = match value.get("data")? {
                Value::Array(records) => {
                    let fields = records.first()?.get("attributes")?;
                    let label = fields.get("label")?.text()?;
                    let code = fields
                        .get("code")
                        .and_then(Value::text)
                        .filter(|code| *code != label);
                    (
                        1,
                        code.map_or_else(|| label.to_owned(), |code| format!("{code} · {label}")),
                    )
                }
                grid => (
                    0,
                    format!(
                        "{:.1} {}",
                        grid.get("value")?.number()?,
                        grid.get("units")?.text()?
                    ),
                ),
            };
            Some((priority, record, layer))
        })
        .max_by_key(|(priority, _, _)| *priority);
    if let Some((_, record, layer)) = offline {
        p.wrap(&record, Rect::new(x, y, w, 42.), 15., 0.23, LABEL);
        ui.text(
            &format!("{} · {}", layer.title, layer.scale),
            x,
            y + 43.,
            w,
            38.,
        );
    } else if state.body == Body::Earth {
        p.wrap(
            ROCK_CLASSES[data::lithology(lat, lon) as usize],
            Rect::new(x, y, w, 34.),
            16.,
            0.23,
            LABEL,
        );
        ui.text(data::LITHOLOGY_CREDIT, x, y + 32., w, 30.);
    } else if let Some(unit) = state.body.geology().and_then(|grid| grid.at(lat, lon)) {
        p.wrap(
            &format!("{} · {}", unit.code, unit.name),
            Rect::new(x, y, w, 36.),
            15.,
            0.23,
            LABEL,
        );
        ui.text(state.body.geologic_credit(), x, y + 39., w, 30.);
    } else {
        p.title("Surface mosaic", x, y, 16., 0.23, LABEL);
        ui.text(state.surface_credit(), x, y + 32., w, 32.);
    }
    y += 91.;
    if state.datasets.iter().any(|p| p.pack.body == state.body) {
        ui.link(
            Rect::new(x - 2., y, w, 26.),
            "Offline source records ↗",
            Action::PackRecords(lat, lon),
        );
        y += 31.;
    }
    if state.theme == Theme::User
        && let Some((_, _, name)) = state.custom.iter().find(|(body, _, _)| *body == state.body)
    {
        ui.text(name, x, y, w, 37.);
        y += 41.;
    }
    ui.heading("RECORD SOURCE", x, y);
    y += 21.;
    ui.text(credit, x, y, w, 41.);
    if let Some(url) = citation {
        ui.link(
            Rect::new(x - 2., y + 34., w, 27.),
            "Read the research ↗",
            Action::Source(url),
        );
        y += 56.;
    } else if state
        .selection_site()
        .is_some_and(|site| !site.url.is_empty())
    {
        ui.link(
            Rect::new(x - 2., y + 34., w, 27.),
            "Catalogue record ↗",
            Action::SiteSource,
        );
        y += 56.;
    } else {
        y += 42.;
    }
    if y + 77. < side.bottom() && study.is_some() {
        ui.button(
            Rect::new(x, y + 10., w, 34.),
            "Open linked simulation",
            Action::MappedExperiment,
            true,
        );
        if study
            .and_then(|study| study.request.get("transect"))
            .and_then(|transect| transect.get("name"))
            .and_then(Value::text)
            .is_some_and(|name| name.starts_with(super::thin_section::STUDY_NAME))
        {
            ui.link(
                Rect::new(x - 2.0, y + 49.0, w, 27.0),
                "Nearby BGS thin sections…",
                Action::ThinSections,
            );
        } else {
            ui.text(
                "Review the measured chemistry and model inputs for this site.",
                x,
                y + 51.,
                w,
                56.,
            );
        }
    } else if y + 77. < side.bottom() && state.body == Body::Earth {
        let has_sample = state
            .selection_site()
            .is_some_and(|site| site.scenario.is_some());
        ui.button(
            Rect::new(x, y + 10., w, 34.),
            if has_sample {
                "Simulate this sample"
            } else {
                "Open reference simulation"
            },
            Action::Simulation,
            true,
        );
        ui.text(if has_sample {
            "Uses the imported pH, calcium and carbon. Review the remaining settings before use."
        } else {
            "Explore buffered calcite kinetics using a synthetic water composition."
        }, x, y + 51., w, 56.);
    }
}

fn slider(ui: &mut Ui, rect: Rect, progress: f64) {
    let x = rect.x() + rect.w() * progress.clamp(0., 1.);
    let y = rect.y() + rect.h() * 0.5;
    ui.paint.line(
        Point { x: rect.x(), y },
        Point { x: rect.right(), y },
        RULE,
        2.,
    );
    ui.paint
        .line(Point { x: rect.x(), y }, Point { x, y }, ACCENT, 2.);
    ui.paint.circle(Point { x, y }, 5.2, ACCENT, Some(PANEL));
    ui.click(rect, Action::Scrub);
}

fn simulation(ui: &mut Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let left = layout.left;
    let right = layout.right;
    let middle = layout.middle;
    let x = left.x() + 17.;
    let w = left.w() - 34.;
    let y = left.y() + 23.;
    ui.heading("SCENARIO", x, y);
    p.wrap(
        &state.scenario_name,
        Rect::new(x, y + 28., w, 61.),
        20.,
        0.32,
        LABEL,
    );
    ui.text(
        "A batch mineral–water reaction with buffered pH and prescribed ionic strength at 25 °C.",
        x,
        y + 100.,
        w,
        79.,
    );
    ui.button(
        Rect::new(x, y + 181., w, 34.),
        "Edit inputs",
        Action::Edit,
        true,
    );
    ui.button(
        Rect::new(x, y + 222., w, 34.),
        "Compare scenarios",
        Action::Experiment,
        false,
    );
    ui.button(
        Rect::new(x, y + 263., w, 34.),
        "Whole-rock equilibrium",
        Action::WholeRockExample,
        false,
    );
    ui.button(
        Rect::new(x, y + 304., w, 34.),
        "Amphibolite benchmark",
        Action::AmphiboliteBenchmark,
        false,
    );
    ui.link(
        Rect::new(x, y + 350., w, 29.),
        "Model assumptions ↗",
        Action::Guide(2),
    );
    ui.heading("METHOD", x, y + 407.);
    ui.text("Activity-corrected equilibrium speciation and adaptive implicit integration of a saturation-driven rate law.", x, y + 433., w, 100.);

    let x = middle.x() + 24.;
    let y = middle.y() + 23.;
    p.title("Calcite reaction", x, y, 25., 0.38, LABEL);
    p.title("Mineral inventory over time", x, y + 42., 13., 0., QUIET);
    let chart = Rect::new(x, y + 79., middle.w() - 48., middle.h() - 236.);
    reaction_chart(p, chart, state);
    let strip = Rect::new(x, chart.bottom() + 25., chart.w(), 65.);
    p.rounded(strip, 8., CHROME, Some(RULE));
    let label = if state.playback { "Pause" } else { "Play" };
    ui.button(
        Rect::new(strip.x() + 10., strip.y() + 17., 56., 29.),
        label,
        Action::Play,
        state.playback,
    );
    ui.button(
        Rect::new(strip.x() + 73., strip.y() + 17., 26., 29.),
        "‹",
        Action::Step(-0.05),
        false,
    );
    ui.button(
        Rect::new(strip.right() - 38., strip.y() + 17., 26., 29.),
        "›",
        Action::Step(0.05),
        false,
    );
    slider(
        ui,
        Rect::new(strip.x() + 112., strip.y() + 16., strip.w() - 162., 30.),
        state.run_index as f64 / (state.run.points.len() - 1) as f64,
    );

    let x = right.x() + 18.;
    let w = right.w() - 36.;
    let y = right.y() + 23.;
    ui.heading("AT THE CURSOR", x, y);
    let point = state.run.points[state.run_index];
    p.title(
        &format!("{:.2} h", point.hours),
        x,
        y + 24.,
        31.,
        0.35,
        LABEL,
    );
    let si = point
        .species
        .si()
        .map_or("Undefined".into(), |value| format!("{value:+.4}"));
    for (index, (name, value)) in [
        ("Saturation index", si),
        (
            "Calcite inventory",
            format!("{:.3} mmol/kg water", point.remaining_calcite * 1000.),
        ),
        (
            "Dissolved calcium",
            format!("{:.3} mmol/kg water", point.calcium * 1000.),
        ),
        (
            "Inorganic carbon",
            format!("{:.3} mmol/kg water", point.carbon * 1000.),
        ),
        (
            "Net dissolution",
            format!("{:+.3} mmol/kg water", point.dissolved * 1000.),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let line = y + 79. + index as f64 * 57.;
        ui.rule(Rect::new(x, line, w, 1.), line);
        ui.heading(name, x, line + 9.);
        p.title(
            &value,
            x,
            line + 27.,
            15.,
            0.25,
            if index == 0 { TEAL } else { LABEL },
        );
    }
    ui.text(MODEL, x, y + 377., w, 24.);
}

fn reaction_chart(p: &Painter, view: Rect, state: &State) {
    p.rounded(view, 8., CHROME, Some(RULE));
    let plot = Rect::new(
        view.x() + 59.,
        view.y() + 47.,
        view.w() - 83.,
        view.h() - 94.,
    );
    let limit = state
        .run
        .points
        .iter()
        .map(|point| point.remaining_calcite)
        .fold(0., f64::max)
        .max(0.00001);
    let project = |point: &crate::science::Point| Point {
        x: plot.x() + plot.w() * point.hours / state.run.input.hours,
        y: plot.bottom() - plot.h() * point.remaining_calcite / (limit * 1.1),
    };
    p.title(
        "Calcite remaining · mmol/kg water",
        view.x() + 13.,
        view.y() + 13.,
        12.,
        0.2,
        MUTED,
    );
    for i in 0..=5 {
        let fraction = f64::from(i) / 5.;
        let y = plot.bottom() - plot.h() * fraction;
        p.line(
            Point { x: plot.x(), y },
            Point { x: plot.right(), y },
            RULE,
            0.65,
        );
        p.title(
            &format!("{:.2}", limit * 1100. * fraction),
            view.x() + 14.,
            y - 6.,
            10.5,
            0.,
            QUIET,
        );
    }
    for i in 0..=4 {
        let fraction = f64::from(i) / 4.;
        let x = plot.x() + plot.w() * fraction;
        p.title(
            &format!("{:.2}", fraction * state.run.input.hours),
            x - 12.,
            plot.bottom() + 12.,
            10.5,
            0.,
            QUIET,
        );
    }
    p.title(
        "hours",
        plot.right() - 23.,
        view.bottom() - 18.,
        10.,
        0.12,
        QUIET,
    );
    p.path(
        state.run.points.iter().map(|point| Some(project(point))),
        ACCENT,
        2.7,
    );
    let at = project(&state.run.points[state.run_index]);
    p.line(
        Point {
            x: at.x,
            y: plot.y(),
        },
        Point {
            x: at.x,
            y: plot.bottom(),
        },
        TEAL,
        0.9,
    );
    p.circle(at, 5.1, ACCENT, Some(CHROME));
}

fn crystals(ui: &mut Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let left = layout.left;
    let right = layout.right;
    let middle = layout.middle;
    let x = left.x() + 17.;
    let y = left.y() + 23.;
    let w = left.w() - 34.;
    ui.heading("STRUCTURE", x, y);
    ui.button(
        Rect::new(x, y + 29., w, 34.),
        "Calcite unit cell",
        Action::Crystal(false),
        !state.show_ion,
    );
    ui.button(
        Rect::new(x, y + 73., w, 34.),
        "Carbonate group",
        Action::Crystal(true),
        state.show_ion,
    );
    ui.heading("DISPLAY", x, y + 144.);
    ui.layer(
        Rect::new(x, y + 169., w, 29.),
        "Labeled sketch",
        TEAL,
        state.sketch,
        Action::Sketch,
    );
    ui.button(
        Rect::new(x, y + 212., w, 32.),
        "Reset view",
        Action::Reset,
        false,
    );
    let structure = if state.show_ion {
        &state.ion
    } else {
        &state.crystal
    };
    p.clip(middle, || {
        scene::crystal(
            p,
            middle.inset(18.),
            structure,
            state.orientation[0],
            state.orientation[1],
            state.crystal_zoom,
            state.sketch,
        )
    });
    p.title(
        if state.show_ion {
            "Carbonate  CO₃²⁻"
        } else {
            "Calcite  CaCO₃"
        },
        middle.x() + 21.,
        middle.y() + 23.,
        23.,
        0.35,
        LABEL,
    );
    p.title(
        if state.show_ion {
            "Local coordination from the crystal"
        } else {
            "Conventional hexagonal unit cell"
        },
        middle.x() + 21.,
        middle.y() + 61.,
        12.,
        0.,
        QUIET,
    );

    let x = right.x() + 18.;
    let y = right.y() + 23.;
    let w = right.w() - 36.;
    ui.heading("CRYSTALLOGRAPHIC RECORD", x, y);
    p.title(
        if state.show_ion {
            "Carbonate group"
        } else {
            "Trigonal calcite"
        },
        x,
        y + 26.,
        22.,
        0.3,
        LABEL,
    );
    ui.text(if state.show_ion { "Three nearest oxygen sites around carbon, including symmetry-equivalent sites across cell faces." } else { "Space group R−3c. Six formula units per conventional cell. Distances are expressed in ångströms." }, x, y + 68., w, 91.);
    ui.rule(Rect::new(x, y + 167., w, 1.), y + 167.);
    for (i, (element, label)) in [
        (Element::Ca, "Calcium"),
        (Element::C, "Carbon"),
        (Element::O, "Oxygen"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = y + 192. + i as f64 * 29.;
        let [r, g, b] = element.render_color();
        p.circle(
            Point {
                x: x + 6.,
                y: y + 8.,
            },
            4.2,
            Color::rgb(r, g, b),
            None,
        );
        p.title(label, x + 19., y, 13., 0., MUTED);
    }
    ui.text(crystal::SOURCE, x, y + 301., w, 41.);
    ui.link(
        Rect::new(x - 3., y + 346., w, 28.),
        "Open the CIF record ↗",
        Action::Source("https://www.crystallography.net/cod/9009668.html"),
    );
}

type GuideChapter = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);
const GUIDE: [GuideChapter; 4] = [
    (
        "Getting started",
        "Your geoscience workbench",
        &[
            (
                "Move around a body",
                "Choose a body in the Atlas. Drag to rotate, scroll to zoom, or enter any latitude and east longitude. Click the map to inspect that position.",
            ),
            (
                "Inspect the evidence",
                "Use Data sources and Manage layers to explore maps, terrain, faults, fossils and samples. Check the source, scale and coverage in the map inspector.",
            ),
            (
                "Run and share a study",
                "Link a measured assay with its survey unit, run a supported simulation, and save a project you can reopen offline. The CLI and MCP use the same calculations.",
            ),
        ],
        "Quick-Start.md",
    ),
    (
        "Coverage",
        "Layer sources and coverage",
        &[
            (
                "Earth",
                "Global NASA imagery, NASA and GEBCO land and ocean displays, GLiM rock classes and Bird plate boundaries. The 2025 USGS catalog includes earthquakes of reported magnitude 5 or larger.",
            ),
            (
                "Moon, Mars and other bodies",
                "Eight body views, with global USGS geology on Moon and Mars, and searchable IAU feature centroids on seven bodies. Use the data inventory to check source resolution and coordinate frames.",
            ),
            (
                "Install source geology",
                "Use Data sources to add an extracted atlas pack and select geological layers. Click the map to read source records.",
            ),
        ],
        "Atlas-Packs.md",
    ),
    (
        "Methods",
        "How the calculations work",
        &[
            (
                "Aqueous speciation",
                "Seven dissolved species are resolved at fixed pH and 25 °C with Davies activity corrections and enough assumptions to close the calcium and carbon balances.",
            ),
            (
                "Kinetics",
                "The rate law depends on calcite saturation. An adaptive implicit method follows dissolution or precipitation and keeps the inventory inside physically feasible bounds.",
            ),
            (
                "Independent context",
                "The 0–120 Ma track view uses two positions returned by GPlates. The atlas classes and plate boundaries carry geographic context. Measured or explicitly assumed chemistry supplies the reaction.",
            ),
        ],
        "Methods.md",
    ),
    (
        "Interoperability",
        "Take the work with you",
        &[
            (
                "Export",
                "Write an Excel workbook or CSV table, a PDF summary, a replayable JSON scenario, a video of the trajectory, or OBJ geometry for the calcite crystal.",
            ),
            (
                "Use an agent",
                "Connect your own MCP harness to the local solver. It can inspect source packs, prepare an experiment and compare results using the same science as the manual workflow.",
            ),
            (
                "Use offline",
                "Bundled views and the solver run locally. Source links open your default browser when you want to read the original publication.",
            ),
        ],
        "Agent-Integration.md",
    ),
];

fn guide(ui: &mut Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let l = layout.left;
    ui.heading("GUIDE", l.x() + 17., l.y() + 23.);
    for (i, (name, _, _, _)) in GUIDE.iter().enumerate() {
        ui.button(
            Rect::new(l.x() + 17., l.y() + 52. + i as f64 * 46., l.w() - 34., 34.),
            name,
            Action::Guide(i),
            state.guide == i,
        );
    }
    let (_, title, sections, page) = GUIDE[state.guide];
    let center = layout.middle;
    let x = center.x() + 28.;
    let w = center.w() - 56.;
    p.wrap(
        title,
        Rect::new(x, center.y() + 25., w, 72.),
        26.,
        0.36,
        LABEL,
    );
    if state.guide == 0 {
        p.wrap(
            MOTTO,
            Rect::new(x, center.y() + 61., w, 34.),
            14.,
            0.15,
            ACCENT,
        );
    }
    for (i, (heading, text)) in sections.iter().enumerate() {
        let y = center.y() + 99. + i as f64 * 127.;
        ui.rule(Rect::new(x, y, w, 1.), y);
        p.title(heading, x, y + 16., 16., 0.27, LABEL);
        p.wrap(text, Rect::new(x, y + 47., w, 74.), 14., 0., MUTED);
    }
    let r = layout.right;
    ui.heading("REFERENCE", r.x() + 18., r.y() + 23.);
    ui.text("The project wiki includes exact data versions, export formats, parameter units and example agent configurations.", r.x() + 18., r.y() + 59., r.w() - 36., 90.);
    let url = match page {
        "Atlas-Packs.md" => concat!(
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/",
            "Atlas-Packs.md"
        ),
        "Methods.md" => concat!(
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/",
            "Methods.md"
        ),
        "Agent-Integration.md" => concat!(
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/",
            "Agent-Integration.md"
        ),
        _ => concat!(
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/",
            "Quick-Start.md"
        ),
    };
    debug_assert!(url.starts_with(PAPER));
    ui.link(
        Rect::new(r.x() + 16., r.y() + 145., r.w() - 33., 32.),
        "Read this chapter ↗",
        Action::Source(url),
    );
}
