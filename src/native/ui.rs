mod atlas;
mod atlas_panels;
mod workspaces;

pub(super) use atlas::atlas_scale;

use super::ffi::{Color, Painter, Point, Rect};
use super::scene::SPACE;
use super::{Action, Hit, Mode, PlateBoundary, State, study_view};

pub(super) const CHROME: Color = Color::rgb(23, 31, 42);
pub(super) const PANEL: Color = Color::rgb(26, 35, 46);
pub(super) const CARD: Color = Color::rgb(31, 42, 55);
pub(super) const RULE: Color = Color::rgb(54, 68, 85);
pub(super) const LABEL: Color = Color::rgb(237, 238, 238);
pub(super) const MUTED: Color = Color::rgb(173, 187, 204);
pub(super) const QUIET: Color = Color::rgb(136, 157, 178);
pub(super) const ACCENT: Color = Color::rgb(244, 174, 131);
pub(super) const TEAL: Color = Color::rgb(119, 200, 197);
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
        Mode::Atlas => atlas::draw(&mut ui, state, &layout),
        Mode::Simulation => workspaces::simulation(&mut ui, state, &layout),
        Mode::Crystals => workspaces::crystals(&mut ui, state, &layout),
        Mode::Guide => workspaces::guide(&mut ui, state, &layout),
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
        Rect::new(top.right() - 256., 14., 62., 34.),
        "AI",
        Action::AskAssistant,
        state.assistant_job.is_some() || state.study.advice.is_some(),
    );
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
