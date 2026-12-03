use super::ffi::{
    Color, NIL, Obj, Painter, Point, Rect, Sel, Size, allocation, class, register, release,
    selector, send, string,
};
use super::{modal, with_modal};
use crate::json::Value;
use crate::metapelite::diagram::{
    Cell, CellStatus, Diagram, PRESENCE_WT_PERCENT, PRESSURE_NODES, Sampling, Section,
    TEMPERATURE_NODES,
};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 272.0;
const GRID: Rect = Rect {
    origin: Point { x: 56.0, y: 28.0 },
    size: Size {
        width: 528.0,
        height: 179.0,
    },
};
const BASE: Color = Color::rgb(21, 29, 39);
const TEXT: Color = Color::rgb(227, 238, 248);
const BRACKET: Color = Color::rgb(164, 124, 65);
const LIMIT: Color = Color::rgb(145, 100, 154);
const UNAVAILABLE: Color = Color::rgb(152, 80, 83);
const FIELDS: [Color; 12] = [
    Color::rgb(46, 115, 118),
    Color::rgb(56, 89, 134),
    Color::rgb(79, 115, 87),
    Color::rgb(88, 74, 131),
    Color::rgb(64, 104, 127),
    Color::rgb(111, 91, 71),
    Color::rgb(56, 108, 152),
    Color::rgb(78, 103, 141),
    Color::rgb(43, 118, 92),
    Color::rgb(92, 86, 121),
    Color::rgb(121, 94, 106),
    Color::rgb(99, 117, 65),
];

pub(super) struct View {
    diagram: Diagram,
    sampling: Sampling,
    finished: Vec<Section>,
    pending: Option<Receiver<Result<Section, String>>>,
    failed: Option<String>,
    selected_section: usize,
    selected_cell: Option<usize>,
    chart: Obj,
    details: Obj,
    export: Obj,
}

fn plot_point(diagram: &Diagram, pressure: f64, temperature: f64) -> Point {
    let p = &diagram.pressure_gpa;
    let t = &diagram.temperature_c;
    Point {
        x: GRID.x() + GRID.w() * (temperature - t[0]) / (t[TEMPERATURE_NODES - 1] - t[0]),
        y: GRID.bottom() - GRID.h() * (pressure - p[0]) / (p[PRESSURE_NODES - 1] - p[0]),
    }
}

fn cell_rect(diagram: &Diagram, cell: &Cell<'_>) -> Rect {
    let [p_lo, p_hi] = cell.pressure_gpa;
    let [t_lo, t_hi] = cell.temperature_c;
    let lower_left = plot_point(diagram, p_lo, t_lo);
    let upper_right = plot_point(diagram, p_hi, t_hi);
    Rect::new(
        lower_left.x,
        upper_right.y,
        upper_right.x - lower_left.x,
        lower_left.y - upper_right.y,
    )
}

fn field_color(assemblage: &[&str]) -> Color {
    let hash = assemblage
        .iter()
        .flat_map(|code| code.bytes().chain([0]))
        .fold(2166136261u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(16777619)
        });
    FIELDS[hash as usize % FIELDS.len()]
}

fn hatch(painter: &Painter, rect: Rect, color: Color) {
    painter.fill(rect, BASE);
    painter.clip(rect, || {
        let mut x = rect.x() - rect.h();
        while x < rect.right() {
            painter.line(
                Point {
                    x,
                    y: rect.bottom(),
                },
                Point {
                    x: x + rect.h(),
                    y: rect.y(),
                },
                color,
                1.2,
            );
            x += 6.0;
        }
    });
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| {
        views.diagram.read(|view| {
            let painter = Painter::current();
            painter.rounded(Rect::new(0.0, 0.0, WIDTH, HEIGHT), 8.0, BASE, None);
            let section = view.finished.get(view.selected_section);
            let mut selection = None;
            if let Some(section) = section {
                for (index, cell) in section.cells(&view.diagram).enumerate() {
                    let rect = cell_rect(&view.diagram, &cell);
                    match cell.status() {
                        CellStatus::SampledAgreement => {
                            painter.fill(rect, field_color(&cell.corners[0].assemblage()));
                        }
                        CellStatus::PhaseChangeBracket => hatch(&painter, rect, BRACKET),
                        CellStatus::SearchLimit => hatch(&painter, rect, LIMIT),
                        CellStatus::Unavailable => hatch(&painter, rect, UNAVAILABLE),
                    }
                    if view.sampling == Sampling::Adaptive {
                        painter.rounded(
                            rect,
                            0.0,
                            Color(0, 0, 0, 0),
                            Some(Color(226, 235, 248, 45)),
                        );
                    }
                    if view.selected_cell == Some(index) {
                        selection = Some(rect);
                    }
                }
            }

            let pressure = &view.diagram.pressure_gpa;
            let temperature = &view.diagram.temperature_c;
            let plot_point = |p, t| plot_point(&view.diagram, p, t);
            let tick = Color(226, 235, 248, 68);
            painter.title("Pressure (GPa)", 13.0, 7.0, 11.5, 0.4, TEXT);
            for &p in pressure.iter().step_by(2) {
                let left = plot_point(p, temperature[0]);
                painter.line(
                    left,
                    plot_point(p, temperature[TEMPERATURE_NODES - 1]),
                    tick,
                    0.7,
                );
                painter.centered(
                    &format!("{p:.2}"),
                    Rect::new(10.0, left.y - 7.0, 43.0, 14.0),
                    10.5,
                    0.2,
                    TEXT,
                );
            }
            for &t in temperature.iter().step_by(4) {
                let bottom = plot_point(pressure[0], t);
                painter.line(
                    bottom,
                    plot_point(pressure[PRESSURE_NODES - 1], t),
                    tick,
                    0.7,
                );
                painter.centered(
                    &format!("{t:.0}"),
                    Rect::new(bottom.x - 14.0, 209.0, 28.0, 14.0),
                    10.5,
                    0.2,
                    TEXT,
                );
            }
            painter.centered(
                "Temperature (°C)",
                Rect::new(GRID.x(), 226.0, GRID.w(), 15.0),
                11.5,
                0.4,
                TEXT,
            );
            if let Some(rect) = selection {
                painter.rounded(rect.inset(1.0), 1.0, Color(227, 238, 248, 33), Some(TEXT));
            }
            let path = || {
                view.diagram
                    .path
                    .iter()
                    .map(|point| Some(plot_point(point.pressure_gpa, point.temperature_c)))
            };
            painter.path(path(), BASE, 5.0);
            painter.path(path(), TEXT, 2.0);
            for point in view
                .diagram
                .path
                .iter()
                .filter(|point| point.waypoint.is_some())
            {
                painter.circle(
                    plot_point(point.pressure_gpa, point.temperature_c),
                    3.7,
                    BASE,
                    Some(TEXT),
                );
            }
            for (x, label, color) in [
                (15.0, "Path", TEXT),
                (82.0, "Agreed corners", FIELDS[0]),
                (220.0, "Phase bracket", BRACKET),
                (358.0, "Search limit", LIMIT),
                (475.0, "Unavailable", UNAVAILABLE),
            ] {
                let marker = Rect::new(x, 250.0, 16.0, 9.0);
                if x >= 220.0 {
                    hatch(&painter, marker, color);
                } else {
                    painter.fill(marker, color);
                }
                painter.title(label, x + 21.0, 247.0, 10.5, 0.2, TEXT);
            }
        })
    });
}

fn describe(view: &View) -> String {
    let conditions = view.diagram.sections[view.selected_section];
    let mut message = format!(
        "{:.2} g H₂O / 100 g dry · {:.1}% of Fe is ferric\n",
        conditions.water,
        conditions.ferric * 100.0
    );
    let Some(section) = view.finished.get(view.selected_section) else {
        message.push_str(
            view.failed
                .as_deref()
                .unwrap_or("Calculating this pressure–temperature section…"),
        );
        return message;
    };
    let Some(cell) = view
        .selected_cell
        .and_then(|index| section.cells(&view.diagram).nth(index))
    else {
        let _ = write!(
            message,
            "Select a cell to inspect its sampled assemblages. Phase threshold {PRESENCE_WT_PERCENT:.2} wt%."
        );
        if view.finished.len() < view.diagram.sections.len() {
            let _ = write!(
                message,
                "\n{} of {} sections calculated.",
                view.finished.len(),
                view.diagram.sections.len()
            );
        }
        return message;
    };
    let [p_lo, p_hi] = cell.pressure_gpa;
    let [t_lo, t_hi] = cell.temperature_c;
    let status = match cell.status() {
        CellStatus::SampledAgreement => "Sampled corners agree",
        CellStatus::PhaseChangeBracket => "Neighboring samples differ or are near threshold",
        CellStatus::SearchLimit => "At least one corner reached the search limit",
        CellStatus::Unavailable => "At least one corner failed to solve",
    };
    let _ = writeln!(
        message,
        "{p_lo:.3}–{p_hi:.3} GPa · {t_lo:.1}–{t_hi:.1} °C · {status}",
    );
    let mut candidates = BTreeSet::new();
    for node in cell.corners {
        if let Some(error) = &node.error {
            candidates.insert(error.clone());
        } else {
            let minerals = node
                .assemblage()
                .into_iter()
                .map(crate::whole_rock::phase_name)
                .collect::<Vec<_>>();
            candidates.insert(minerals.join(" + "));
        }
    }
    message.push_str(&candidates.into_iter().collect::<Vec<_>>().join("\n"));
    message
}

fn refresh(view: &View) -> impl FnOnce() + use<> {
    let (chart, details, export) = (view.chart, view.details, view.export);
    let description = describe(view);
    let finished = view.finished.len() == view.diagram.sections.len();
    move || unsafe {
        send!(chart, "setNeedsDisplay:" => (), true => bool);
        send!(details, "setString:" => (), string(&description) => Obj);
        send!(export, "setEnabled:" => (), finished => bool);
    }
}

extern "C" fn choose_section(_: Obj, _: Sel, popup: Obj) {
    let index = unsafe { send!(popup, "indexOfSelectedItem" => isize) };
    let redraw = with_modal(|views| {
        views
            .diagram
            .update(|view| {
                if index >= 0 && (index as usize) < view.diagram.sections.len() {
                    view.selected_section = index as usize;
                    if view.sampling == Sampling::Adaptive {
                        view.selected_cell = None;
                    }
                    Some(refresh(view))
                } else {
                    None
                }
            })
            .flatten()
    });
    if let Some(redraw) = redraw {
        redraw();
    }
}

extern "C" fn mouse_down(chart: Obj, _: Sel, event: Obj) {
    let location = unsafe {
        let window = send!(event, "locationInWindow" => Point);
        send!(chart, "convertPoint:fromView:" => Point, window => Point, NIL => Obj)
    };
    if GRID.contains(location) {
        let redraw = with_modal(|views| {
            views.diagram.update(|view| {
                view.selected_cell = view
                    .finished
                    .get(view.selected_section)
                    .and_then(|section| {
                        section
                            .cells(&view.diagram)
                            .position(|cell| cell_rect(&view.diagram, &cell).contains(location))
                    });
                refresh(view)
            })
        });
        if let Some(redraw) = redraw {
            redraw();
        }
    }
}

extern "C" fn choose_sampling(_: Obj, _: Sel, popup: Obj) {
    let sampling = Sampling::from(unsafe { send!(popup, "indexOfSelectedItem" => isize) } == 1);
    let redraw = with_modal(|views| {
        views.diagram.update(|view| {
            if sampling == view.sampling {
                return None;
            }
            view.sampling = sampling;
            view.finished.clear();
            view.failed = None;
            view.selected_cell = None;
            view.pending = Some(calculate_sections(view.diagram.clone(), sampling));
            Some(refresh(view))
        })
    })
    .flatten();
    if let Some(redraw) = redraw {
        redraw();
    }
}

extern "C" fn poll(_: Obj, _: Sel, _: Obj) {
    let redraw = with_modal(|views| {
        views.diagram.update(|view| {
            let pending = view.pending.as_ref()?;
            let count = view.finished.len();
            while view.finished.len() < view.diagram.sections.len() {
                match pending.try_recv() {
                    Ok(Ok(section)) => view.finished.push(section),
                    Ok(Err(error)) => {
                        view.failed = Some(error);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        view.failed =
                            Some("The diagram worker stopped before all sections finished.".into());
                        break;
                    }
                }
            }
            let changed = view.finished.len() != count || view.failed.is_some();
            if view.finished.len() == view.diagram.sections.len() || view.failed.is_some() {
                view.pending = None;
            }
            changed.then(|| refresh(view))
        })
    })
    .flatten();
    if let Some(redraw) = redraw {
        redraw();
    }
}

extern "C" fn press_button(_: Obj, _: Sel, button: Obj) {
    modal::stop(unsafe { send!(button, "tag" => isize) });
}

fn calculate_sections(diagram: Diagram, sampling: Sampling) -> Receiver<Result<Section, String>> {
    let (sender, pending) = mpsc::channel();
    std::thread::spawn(move || {
        for &conditions in &diagram.sections {
            let section = diagram.calculate(conditions, sampling);
            let failed = section.is_err();
            if sender.send(section).is_err() || failed {
                return;
            }
        }
    });
    pending
}

pub(super) fn show(result: &Value) -> Result<(), String> {
    let diagram = Diagram::from_path(result)?;
    let labels: Vec<_> = diagram
        .sections
        .iter()
        .map(|section| section.label.to_owned())
        .collect();
    let sampling = Sampling::Rectangular;
    let pending = calculate_sections(diagram.clone(), sampling);
    let mut view_class = class(c"PalikoiPhaseDiagram");
    if view_class.is_null() {
        view_class = register(
            c"PalikoiPhaseDiagram",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), super::yes as *const (), c"B@:"),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
                (selector("mouseDown:\0"), mouse_down as *const (), c"v@:@"),
                (
                    selector("chooseSection:\0"),
                    choose_section as *const (),
                    c"v@:@",
                ),
                (
                    selector("chooseSampling:\0"),
                    choose_sampling as *const (),
                    c"v@:@",
                ),
                (selector("poll:\0"), poll as *const (), c"v@:@"),
                (
                    selector("pressButton:\0"),
                    press_button as *const (),
                    c"v@:@",
                ),
                (
                    selector("windowShouldClose:\0"),
                    modal::close as *const (),
                    c"B@:@",
                ),
            ],
        );
    }
    let report = unsafe {
        let frame = Rect::new(0.0, 0.0, WIDTH + 32.0, HEIGHT + 174.0);
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            frame => Rect, 1usize | 2 => usize, 2usize => usize, false => bool);
        send!(window, "setReleasedWhenClosed:" => (), false => bool);
        let title = format!("Phase diagram · {}", diagram.assay_id);
        send!(window, "setTitle:" => (), string(&title) => Obj);
        let container = send!(window, "contentView" => Obj);
        let chart = send!(allocation(view_class), "initWithFrame:" => Obj, Rect::new(16.0, 131.0, WIDTH, HEIGHT) => Rect);
        send!(chart, "setAccessibilityElement:" => (), true => bool);
        send!(chart, "setAccessibilityRole:" => (), string("AXImage") => Obj);
        send!(chart, "setAccessibilityLabel:" => (), string("Pressure-temperature equilibrium phase diagram. Click or tap to inspect assemblages.") => Obj);
        send!(window, "setDelegate:" => (), chart => Obj);
        let popup = super::popup(
            Rect::new(16.0, HEIGHT + 139.0, WIDTH - 176.0, 26.0),
            &labels,
        );
        send!(popup, "setAccessibilityLabel:" => (), string("Water and ferric iron section") => Obj);
        send!(popup, "setTarget:" => (), chart => Obj);
        send!(popup, "setAction:" => (), selector("chooseSection:\0") => Sel);
        let sampling_popup = super::popup(
            Rect::new(WIDTH - 152.0, HEIGHT + 139.0, 168.0, 26.0),
            &["Rectangular grid".into(), "Adaptive grid".into()],
        );
        send!(sampling_popup, "setAccessibilityLabel:" => (), string("Phase diagram sampling") => Obj);
        send!(sampling_popup, "setTarget:" => (), chart => Obj);
        send!(sampling_popup, "setAction:" => (), selector("chooseSampling:\0") => Sel);
        let details_frame = Rect::new(16.0, 45.0, WIDTH, 78.0);
        let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, details_frame => Rect);
        let details =
            send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, details_frame => Rect);
        send!(details, "setEditable:" => (), false => bool);
        send!(details, "setFont:" => (), super::ffi::font(12.0, 0.1) => Obj);
        send!(details, "setTextContainerInset:" => (), Size { width: 6.0, height: 4.0 } => Size);
        send!(details, "setAccessibilityLabel:" => (), string("Selected phase diagram pressure, temperature, and stable minerals") => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), details => Obj);
        let button = |title, x, width, code| {
            let button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string(title) => Obj, chart => Obj, selector("pressButton:\0") => Sel);
            send!(button, "setFrame:" => (), Rect::new(x, 11.0, width, 27.0) => Rect);
            send!(button, "setTag:" => (), code => isize);
            send!(button, "setAccessibilityLabel:" => (), string(title) => Obj);
            button
        };
        let back = button("Back to path", 16.0, 112.0, 0);
        let export = button("Save diagram JSON", WIDTH - 138.0, 154.0, 1);
        for view in [scroll, chart, popup, sampling_popup, back, export] {
            send!(container, "addSubview:" => (), view => Obj);
        }
        let view = View {
            diagram,
            sampling,
            pending: Some(pending),
            finished: vec![],
            failed: None,
            selected_section: 0,
            selected_cell: None,
            chart,
            details,
            export,
        };
        refresh(&view)();
        let timer = send!(class(c"NSTimer"), "timerWithTimeInterval:target:selector:userInfo:repeats:" => Obj,
            0.15 => f64, chart => Obj, selector("poll:\0") => Sel, NIL => Obj, true => bool);
        send!(timer, "retain" => Obj);
        let outcome = with_modal(|views| {
            views.diagram.present(view, || {
            let run_loop = send!(class(c"NSRunLoop"), "currentRunLoop" => Obj);
            send!(run_loop, "addTimer:forMode:" => (), timer => Obj, string("NSModalPanelRunLoopMode") => Obj);
            send!(window, "center" => ());
            send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
            let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
            send!(app, "runModalForWindow:" => isize, window => Obj)
        })
        });
        send!(window, "orderOut:" => (), NIL => Obj);
        send!(window, "setDelegate:" => (), NIL => Obj);
        send!(timer, "invalidate" => ());
        for object in [timer, details, scroll, popup, sampling_popup, chart, window] {
            release(object);
        }
        let (response, view) = outcome?;
        (response == 1)
            .then(|| view.diagram.report(&view.finished))
            .transpose()?
    };
    if let Some(report) = report {
        let panel = unsafe { send!(class(c"NSSavePanel"), "savePanel" => Obj) };
        unsafe {
            send!(panel, "setNameFieldStringValue:" => (), string("phase-diagram.json") => Obj);
        }
        if let Some(path) = super::panel_path(panel) {
            crate::experiment::save(&path, &report)?;
        }
    }
    Ok(())
}
