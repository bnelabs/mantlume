use super::ffi::{Color, Painter, Point, Rect};
use super::pack_view;
use super::scene::{self, Projection, SPACE};
use super::{Action, Hit, Layer, Mode, PAPER, Selection, State, Theme};
use crate::crystal::{self, Element};
use crate::data::{self, Body, FIELD_NOTES, ROCK_CLASSES};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::Dataset;
use crate::science::MODEL;

const CHROME: Color = Color::rgb(23, 31, 42);
const PANEL: Color = Color::rgb(26, 35, 46);
const CARD: Color = Color::rgb(31, 42, 55);
const RULE: Color = Color::rgb(54, 68, 85);
const LABEL: Color = Color::rgb(237, 238, 238);
const MUTED: Color = Color::rgb(173, 187, 204);
const QUIET: Color = Color::rgb(136, 157, 178);
const ACCENT: Color = Color::rgb(244, 174, 131);
const TEAL: Color = Color::rgb(119, 200, 197);
const RUST: Color = Color::rgb(193, 132, 117);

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

struct Ui<'a> {
    paint: &'a Painter,
    hits: Vec<Hit>,
}

impl<'a> Ui<'a> {
    fn click(&mut self, rect: Rect, action: Action) {
        self.hits.push(Hit { rect, action });
    }

    fn button(&mut self, rect: Rect, label: &str, action: Action, active: bool) {
        let color = if active { ACCENT } else { LABEL };
        let fill = if active { Color::rgb(57, 44, 43) } else { CARD };
        let outline = if active {
            Color::rgb(138, 97, 79)
        } else {
            RULE
        };
        self.paint.rounded(rect, 6., fill, Some(outline));
        self.paint.centered(label, rect, 12.5, 0.23, color);
        self.click(rect, action);
    }

    fn link(&mut self, rect: Rect, label: &str, action: Action) {
        self.paint
            .title(label, rect.x() + 3., rect.y() + 5., 12., 0.23, ACCENT);
        self.click(rect, action);
    }

    fn layer(&mut self, rect: Rect, label: &str, mark: Color, shown: bool, action: Action) {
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
        self.click(rect, action);
    }

    fn text(&self, label: &str, x: f64, y: f64, w: f64, h: f64) {
        self.paint
            .wrap(label, Rect::new(x, y, w, h), 13., 0., MUTED);
    }

    fn heading(&self, label: &str, x: f64, y: f64) {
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
    let layout = Layout::new(bounds);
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
    state.hits = ui.hits;
}

fn header(ui: &mut Ui, state: &State, layout: &Layout) {
    let p = ui.paint;
    let top = layout.head;
    let logo = Point { x: 32., y: 31. };
    p.circle(logo, 13., CHROME, Some(ACCENT));
    p.path(
        [(-9., 5.), (-3., 3.), (2., -3.), (9., -5.)].map(|(x, y)| {
            Some(Point {
                x: logo.x + x,
                y: logo.y + y,
            })
        }),
        ACCENT,
        1.15,
    );
    p.path(
        [(-7., -3.), (-1., -6.), (3., -4.), (6., -6.)].map(|(x, y)| {
            Some(Point {
                x: logo.x + x,
                y: logo.y + y,
            })
        }),
        TEAL,
        1.1,
    );
    p.title("Mantlume", 54., 13., 24., 0.4, LABEL);
    if state.mode == Mode::Atlas {
        let count = state.active_layers().count();
        let title = if count == 0 {
            "Offline layers".into()
        } else {
            format!("Offline layers · {count}")
        };
        ui.button(
            Rect::new(174., 15., 134., 32.),
            &title,
            Action::OfflineLayers,
            false,
        );
    }
    let group_width = 365.;
    let start = (top.w() - group_width) * 0.5;
    p.rounded(
        Rect::new(start, 13., group_width, 35.),
        7.,
        SPACE,
        Some(RULE),
    );
    let widths = [76., 105., 91., 81.];
    let mut x = start + 5.;
    for (index, mode) in Mode::ALL.into_iter().enumerate() {
        let rect = Rect::new(x, 16., widths[index], 29.);
        if state.mode == mode {
            p.rounded(rect, 5., Color::rgb(61, 47, 46), None);
        }
        p.centered(
            mode.label(),
            rect,
            13.,
            0.27,
            if state.mode == mode { ACCENT } else { MUTED },
        );
        ui.click(rect, Action::Mode(mode));
        x += widths[index];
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
        Action::Export,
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
    p.title("Offline workspace", 32., foot.y() + 11., 12., 0.2, MUTED);
    let right = format!("v{}", env!("CARGO_PKG_VERSION"));
    p.title(&right, foot.right() - 111., foot.y() + 12., 11., 0.1, QUIET);
    let status = if !state.status.is_empty() {
        state.status.clone()
    } else {
        match state.mode {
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
    if let Some(image) = state.atlas_image(layout.middle) {
        ui.paint.raster(image, layout.middle);
    }
    let p = ui.paint;
    let map = Projection::new(state.camera, layout.middle);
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
        if state.layer(Layer::Grid) {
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
                Selection::Point(lat, lon) => Some((Vec3::from_geo(lat, lon), None)),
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
    atlas_tools(ui, state, layout.middle);
    layers(ui, state, layout.left);
    inspector(ui, state, layout.right);
}

fn atlas_tools(ui: &mut Ui, state: &State, middle: Rect) {
    let p = ui.paint;
    let x = middle.x() + 19.;
    let y = middle.y() + 18.;
    p.title(state.body.name(), x, y, 15., 0.3, LABEL);
    let sub = match state.theme {
        Theme::Imagery => state.body.credit(),
        Theme::Relief => "NASA / GEBCO · land elevation display",
        Theme::Bathymetry => "NASA / GEBCO · seafloor depth display",
        Theme::Geology => state.body.geologic_credit(),
        Theme::User => "Locally imported imagery",
        Theme::Blank => "Reference sphere",
    };
    p.title(sub, x, y + 24., 11.5, 0., QUIET);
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
        let box_rect = Rect::new(x, middle.bottom() - 87., box_w, 62.);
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
        p.title(
            &format!("{:.1} Ma", state.plate_age),
            x + 74.,
            box_rect.y() + 8.,
            12.,
            0.35,
            TEAL,
        );
        p.title("0", x + 75., box_rect.y() + 39., 10., 0., QUIET);
        p.title(
            "120 Ma",
            box_rect.right() - 44.,
            box_rect.y() + 39.,
            10.,
            0.,
            QUIET,
        );
        slider(
            ui,
            Rect::new(x + 92., box_rect.y() + 31., box_w - 148., 26.),
            state.plate_age / 120.,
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
    let mut rows = Vec::new();
    rows.push((
        "Surface imagery",
        Color::rgb(135, 173, 218),
        matches!(state.theme, Theme::Imagery | Theme::Geology),
        Action::Theme(Theme::Imagery),
    ));
    if state.body == Body::Earth {
        rows.extend([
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
            ("Plate motion tracks", TEAL, state.plate_view, Action::Plate),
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
    if FIELD_NOTES.iter().any(|note| note.body == state.body) {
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
    if state.custom.iter().any(|(body, _, _)| *body == state.body) {
        rows.push((
            "Imported imagery",
            TEAL,
            state.theme == Theme::User,
            Action::Theme(Theme::User),
        ));
    }
    for (label, mark, shown, action) in rows {
        ui.layer(Rect::new(x, y, w, 29.), label, mark, shown, action);
        y += 31.;
    }
    y += 13.;
    ui.rule(Rect::new(x, y, w, 1.), y);
    y += 17.;
    ui.heading("NAVIGATE", x, y);
    y += 22.;
    ui.button(
        Rect::new(x, y, w, 29.),
        "Find a place",
        Action::Search,
        false,
    );
    y += 37.;
    ui.button(
        Rect::new(x, y, w, 29.),
        "Go to coordinates",
        Action::Locate,
        false,
    );
    y += 43.;
    if y + 48. < side.bottom() {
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

fn inspector(ui: &mut Ui, state: &State, side: Rect) {
    let p = ui.paint;
    let x = side.x() + 18.;
    let w = side.w() - 36.;
    let mut y = side.y() + 23.;
    if state.plate_view {
        ui.heading("RECONSTRUCTION", x, y);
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
            "METAMORPHIC STUDY SITE",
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
        ui.text(state.body.credit(), x, y + 32., w, 32.);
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
            "Open metamorphic path",
            Action::MappedExperiment,
            true,
        );
        ui.text(
            "Reopen the sample and pressure–temperature path linked to this site.",
            x,
            y + 51.,
            w,
            56.,
        );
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
    ui.link(
        Rect::new(x, y + 309., w, 29.),
        "Model assumptions ↗",
        Action::Guide(2),
    );
    ui.heading("METHOD", x, y + 366.);
    ui.text("Activity-corrected equilibrium speciation and adaptive implicit integration of a saturation-driven rate law.", x, y + 392., w, 123.);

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
        "Explore the atlas",
        &[
            (
                "Move around a body",
                "Choose a body in the Atlas. Drag to rotate, scroll to zoom, or enter any latitude and east longitude. Click the map to inspect that position.",
            ),
            (
                "Compare observations",
                "Turn on plate boundaries, rock classes or earthquake locations. Their source and scale control which conclusions you can draw at a given zoom.",
            ),
            (
                "Run a reaction",
                "Use the reference water or import a sample CSV. In Simulation, edit the inputs or use Compare scenarios to test several temperatures or shallow displacements.",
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
                "Use Import to add an extracted atlas pack. Select the geological layers in Offline layers, then click the map to read the source record.",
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
            "https://github.com/bnelabs/mantlume/blob/main/docs/wiki/",
            "Atlas-Packs.md"
        ),
        "Methods.md" => concat!(
            "https://github.com/bnelabs/mantlume/blob/main/docs/wiki/",
            "Methods.md"
        ),
        "Agent-Integration.md" => concat!(
            "https://github.com/bnelabs/mantlume/blob/main/docs/wiki/",
            "Agent-Integration.md"
        ),
        _ => concat!(
            "https://github.com/bnelabs/mantlume/blob/main/docs/wiki/",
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
