use super::{ACCENT, CHROME, LABEL, Layout, MUTED, QUIET, RULE, TEAL, Ui, slider};
use crate::crystal::{self, Element};
use crate::native::ffi::{Color, Painter, Point, Rect};
use crate::native::scene;
use crate::native::{Action, PAPER, State};
use crate::science::MODEL;

const MOTTO: &str = "To those who lit the way by asking, and those who will ask again.";

pub(super) fn simulation(ui: &mut Ui, state: &State, layout: &Layout) {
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

pub(super) fn crystals(ui: &mut Ui, state: &State, layout: &Layout) {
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

pub(super) fn guide(ui: &mut Ui, state: &State, layout: &Layout) {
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
