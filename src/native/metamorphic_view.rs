use super::ffi::{
    Color, Obj, Painter, Point, Rect, Sel, allocation, class, font, register, release, selector,
    send, string,
};
use super::yes;
use crate::aluminosilicate::{Equilibrium, PHASES};
use crate::json::Value;
use crate::metamorphic::{MAX_P, MAX_T, MIN_P, MIN_T};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;

const WIDTH: f64 = 570.0;
const HEIGHT: f64 = 244.0;
const BASE: Color = Color::rgb(21, 29, 39);
const TEXT: Color = Color::rgb(227, 238, 248);
const GRID: Color = Color(224, 237, 249, 63);
const FIELDS: [Color; 3] = [
    Color::rgb(92, 57, 42),
    Color::rgb(38, 66, 105),
    Color::rgb(25, 83, 79),
];

struct Sample {
    temperature: f64,
    pressure: f64,
    waypoint: bool,
}

struct ModePoint {
    time: f64,
    masses: Vec<f64>,
    boundary: bool,
    waypoint: bool,
}

struct ModePlot {
    labels: Vec<String>,
    points: Vec<ModePoint>,
    live: bool,
}

enum Plot {
    Polymorphs(Vec<Sample>),
    Modes(ModePlot),
}

thread_local! {
    static PLOT: RefCell<Option<Plot>> = const { RefCell::new(None) };
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    let painter = Painter::current();
    PLOT.with_borrow(|plot| match plot {
        Some(Plot::Modes(plot)) => draw_modes(&painter, plot),
        Some(Plot::Polymorphs(path)) => draw_polymorphs(&painter, path),
        None => {}
    });
}

fn draw_polymorphs(painter: &Painter, path: &[Sample]) {
    let graph = Rect::new(43.0, 27.0, WIDTH - 58.0, 153.0);
    let point = |temperature, pressure| Point {
        x: graph.x() + graph.w() * (temperature - MIN_T) / (MAX_T - MIN_T),
        y: graph.bottom() - graph.h() * (pressure - MIN_P) / (MAX_P - MIN_P),
    };
    painter.rounded(Rect::new(0., 0., WIDTH, HEIGHT), 8.0, BASE, None);
    painter.title("Pressure (GPa)", 13.0, 6.0, 11.5, 0.45, TEXT);
    const COLUMNS: usize = 84;
    const ROWS: usize = 44;
    let dx = graph.w() / COLUMNS as f64;
    let dy = graph.h() / ROWS as f64;
    for row in 0..ROWS {
        let y = graph.y() + dy * row as f64;
        let pressure = MAX_P - (MAX_P - MIN_P) * (row as f64 + 0.5) / ROWS as f64;
        let mut run = None::<(usize, Option<usize>)>;
        for column in 0..COLUMNS {
            let t = MIN_T + (MAX_T - MIN_T) * (column as f64 + 0.5) / COLUMNS as f64;
            let field = Equilibrium::at(pressure, t).unique();
            let start = match run {
                Some((start, previous)) if previous == field => start,
                Some((start, previous)) => {
                    painter.fill(
                        Rect::new(
                            graph.x() + dx * start as f64,
                            y,
                            dx * (column - start) as f64,
                            dy,
                        ),
                        previous.map_or(BASE, |i| FIELDS[i]),
                    );
                    column
                }
                None => column,
            };
            run = Some((start, field));
        }
        if let Some((start, field)) = run {
            painter.fill(
                Rect::new(
                    graph.x() + dx * start as f64,
                    y,
                    dx * (COLUMNS - start) as f64,
                    dy,
                ),
                field.map_or(BASE, |i| FIELDS[i]),
            );
        }
    }
    for temperature in [400, 500, 600, 700, 800] {
        let from = point(f64::from(temperature), MIN_P);
        painter.line(from, point(f64::from(temperature), MAX_P), GRID, 0.7);
        painter.centered(
            &temperature.to_string(),
            Rect::new(from.x - 19.0, 184.0, 38.0, 15.0),
            10.5,
            0.15,
            TEXT,
        );
    }
    for pressure in [0.1, 0.4, 0.8, 1.2] {
        let from = point(MIN_T, pressure);
        painter.line(from, point(MAX_T, pressure), GRID, 0.7);
        painter.title(
            &format!("{pressure:.1}"),
            17.0,
            from.y - 7.0,
            10.5,
            0.15,
            TEXT,
        );
    }
    painter.centered(
        "Temperature (°C)",
        Rect::new(graph.x(), 201.0, graph.w(), 15.0),
        11.5,
        0.4,
        TEXT,
    );
    for (index, phase) in PHASES.iter().enumerate() {
        let x = 101.0 + index as f64 * 133.0;
        painter.circle(Point { x, y: 229.0 }, 4.8, FIELDS[index], Some(TEXT));
        painter.title(phase, x + 9.0, 221.0, 11.0, 0.25, TEXT);
    }
    painter.path(
        path.iter().map(|s| Some(point(s.temperature, s.pressure))),
        BASE,
        5.0,
    );
    painter.path(
        path.iter().map(|s| Some(point(s.temperature, s.pressure))),
        TEXT,
        2.1,
    );
    for (index, sample) in path.iter().filter(|sample| sample.waypoint).enumerate() {
        let at = point(sample.temperature, sample.pressure);
        painter.circle(at, 7.8, BASE, Some(TEXT));
        painter.centered(
            &(index + 1).to_string(),
            Rect::new(at.x - 8.0, at.y - 7.8, 16.0, 14.5),
            9.0,
            0.55,
            TEXT,
        );
    }
}

const PHASE_COLORS: [Color; 12] = [
    Color::rgb(62, 129, 157),
    Color::rgb(190, 161, 106),
    Color::rgb(79, 150, 129),
    Color::rgb(173, 106, 86),
    Color::rgb(141, 121, 192),
    Color::rgb(193, 144, 179),
    Color::rgb(151, 162, 91),
    Color::rgb(101, 158, 191),
    Color::rgb(125, 131, 147),
    Color::rgb(110, 175, 192),
    Color::rgb(207, 126, 61),
    Color::rgb(166, 177, 187),
];

fn mode_entries(frame: &Value) -> impl Iterator<Item = (&str, &str, f64)> {
    let phases = match frame.get("phases") {
        Some(Value::Array(phases)) => phases.as_slice(),
        _ => &[],
    };
    phases.iter().filter_map(|phase| {
        Some((
            phase.get("code")?.text()?,
            phase.get("name")?.text()?,
            phase.get("wt_percent")?.number()?,
        ))
    })
}

fn mode_plot(frames: &[Value], live: bool) -> ModePlot {
    let mut peak = BTreeMap::<&str, (&str, f64)>::new();
    for frame in frames {
        for (code, name, mass) in mode_entries(frame) {
            let entry = peak.entry(code).or_insert((name, 0.0));
            entry.1 = entry.1.max(mass);
        }
    }
    let mut phases: Vec<_> = peak.into_iter().collect();
    phases.sort_by(|a, b| b.1.1.total_cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
    let grouped = phases.len() > PHASE_COLORS.len();
    if grouped {
        phases.truncate(PHASE_COLORS.len() - 1);
    }
    let mut labels: Vec<_> = phases
        .iter()
        .map(|(code, (name, _))| match *code {
            "mu" => "K-rich white mica".to_owned(),
            "pat" => "Na-rich white mica".to_owned(),
            "smt" => "magnetite-rich spinel".to_owned(),
            "hemilm" => "Fe–Ti oxide solution".to_owned(),
            _ => (*name).to_owned(),
        })
        .collect();
    if grouped {
        labels.push("other phases".into());
    }
    let points = frames
        .iter()
        .filter_map(|frame| {
            let mut masses = vec![0.0; labels.len()];
            for (code, _, mass) in mode_entries(frame) {
                let index = phases
                    .iter()
                    .position(|entry| entry.0 == code)
                    .unwrap_or(phases.len());
                masses[index] += mass;
            }
            Some(ModePoint {
                time: frame.get("elapsed_myr")?.number()?,
                masses,
                boundary: matches!(
                    frame.get("equilibrium")?.text()?,
                    "phase-boundary" | "search-limit"
                ),
                waypoint: frame.get("waypoint").and_then(Value::text).is_some(),
            })
        })
        .collect();
    ModePlot {
        labels,
        points,
        live,
    }
}

fn draw_modes(painter: &Painter, plot: &ModePlot) {
    let graph = Rect::new(44.0, 25.0, WIDTH - 61.0, 137.0);
    painter.rounded(Rect::new(0.0, 0.0, WIDTH, HEIGHT), 8.0, BASE, None);
    painter.title(
        "Phase amounts (wt% of modelled bulk)",
        13.0,
        6.0,
        11.5,
        0.45,
        TEXT,
    );
    let Some(last) = plot.points.last() else {
        return;
    };
    let x_at = |time| graph.x() + time / last.time * graph.w();
    let y_at = |mass| graph.bottom() - mass / 100.0 * graph.h();
    painter.clip(graph, || {
        for (index, point) in plot.points.iter().enumerate() {
            let left = index
                .checked_sub(1)
                .map_or(0.0, |before| (plot.points[before].time + point.time) / 2.0);
            let right = plot
                .points
                .get(index + 1)
                .map_or(last.time, |next| (next.time + point.time) / 2.0);
            let mut cumulative = 0.0;
            for (mass, color) in point.masses.iter().zip(PHASE_COLORS) {
                let bottom = y_at(cumulative);
                cumulative += mass;
                let top = y_at(cumulative);
                painter.fill(
                    Rect::new(
                        x_at(left),
                        top,
                        x_at(right) - x_at(left) + 0.25,
                        bottom - top,
                    ),
                    color,
                );
            }
            if point.boundary {
                let x = x_at(point.time);
                painter.line(
                    Point { x, y: graph.y() },
                    Point {
                        x,
                        y: graph.y() + 6.0,
                    },
                    TEXT,
                    1.2,
                );
            }
        }
    });
    for mark in [0, 25, 50, 75, 100] {
        let y = y_at(f64::from(mark));
        painter.line(
            Point { x: graph.x(), y },
            Point {
                x: graph.right(),
                y,
            },
            GRID,
            0.6,
        );
        painter.centered(
            &mark.to_string(),
            Rect::new(12.0, y - 6.0, 26.0, 12.0),
            10.0,
            0.15,
            TEXT,
        );
    }
    for (index, point) in plot
        .points
        .iter()
        .filter(|point| point.waypoint)
        .enumerate()
    {
        let x = x_at(point.time);
        painter.line(
            Point { x, y: graph.y() },
            Point {
                x,
                y: graph.bottom(),
            },
            GRID,
            1.0,
        );
        painter.centered(
            &(index + 1).to_string(),
            Rect::new(x - 9.0, 164.0, 18.0, 15.0),
            10.5,
            0.45,
            TEXT,
        );
    }
    painter.title("Elapsed time", 14.0, 184.0, 10.5, 0.25, TEXT);
    painter.title(
        if plot.live {
            "│  Search limit reached"
        } else {
            "│  Unresolved phase boundary"
        },
        311.0,
        184.0,
        10.5,
        0.15,
        TEXT,
    );
    for (index, label) in plot.labels.iter().enumerate() {
        let x = 14.0 + (index % 4) as f64 * 139.0;
        let y = 205.0 + (index / 4) as f64 * 12.0;
        painter.fill(Rect::new(x, y + 2.0, 7.0, 7.0), PHASE_COLORS[index]);
        painter.title(label, x + 10.0, y, 9.9, 0.18, TEXT);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Save,
    Site,
    Diagram,
    Done,
}

pub(super) fn show(result: &Value, title: &str) -> Action {
    let Some(Value::Array(frames)) = result.get("frames") else {
        return Action::Done;
    };
    let format = result.get("format").and_then(Value::text);
    let live = format == Some(crate::metapelite::RESULT_FORMAT);
    let metabasite = format == Some(crate::metabasite::RESULT_FORMAT);
    let coupled = format == Some(crate::metapelite::coupled::RESULT_FORMAT);
    let whole_rock =
        live || metabasite || coupled || format == Some(crate::whole_rock::RESULT_FORMAT);
    let mut path = Vec::with_capacity(frames.len());
    let mut waypoints = String::new();
    let mut count = 0;
    for frame in frames {
        let Some(temperature) = frame.get("temperature_c").and_then(Value::number) else {
            continue;
        };
        let Some(pressure) = frame.get("pressure_gpa").and_then(Value::number) else {
            continue;
        };
        let waypoint = frame.get("waypoint").and_then(Value::text);
        path.push(Sample {
            temperature,
            pressure,
            waypoint: waypoint.is_some(),
        });
        if let Some(waypoint) = waypoint {
            count += 1;
            if whole_rock {
                let mut phases: Vec<_> = mode_entries(frame).collect();
                phases.sort_by(|a, b| b.2.total_cmp(&a.2));
                let phases: Vec<_> = phases
                    .into_iter()
                    .map(|(_, name, wt)| format!("{name} {wt:.1}%"))
                    .collect();
                let time = frame
                    .get("elapsed_myr")
                    .and_then(Value::number)
                    .unwrap_or_default();
                let band = match frame.get("equilibrium").and_then(Value::text) {
                    Some("phase-boundary") => " · near phase boundary",
                    Some("search-limit") => " · search limit reached",
                    _ => "",
                };
                let details = if phases.is_empty() {
                    "Neighboring equilibria differ. See the JSON for candidate assemblages.".into()
                } else {
                    phases.join(" · ")
                };
                let _ = writeln!(
                    waypoints,
                    "{count}. {waypoint} · {time:.1} Myr · {pressure:.3} GPa · {temperature:.1} °C{band}\n   {}",
                    details
                );
                continue;
            }
            let phase = match frame.get("stable_phases") {
                Some(Value::Array(phases)) => phases
                    .iter()
                    .filter_map(Value::text)
                    .collect::<Vec<_>>()
                    .join(" + "),
                _ => String::new(),
            };
            let _ = writeln!(
                waypoints,
                "{count}. {waypoint}   ·   {pressure:.3} GPa   ·   {temperature:.1} °C   ·   {phase}"
            );
        }
    }
    let plot = if whole_rock {
        Plot::Modes(mode_plot(frames, live || coupled))
    } else {
        Plot::Polymorphs(path)
    };
    PLOT.with_borrow_mut(|stored| *stored = Some(plot));
    let mut cls = class(c"TelluDeckMetamorphicChart");
    if cls.is_null() {
        cls = register(
            c"TelluDeckMetamorphicChart",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), yes as *const (), c"B@:"),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
            ],
        );
    }
    let has_site = result.get("request").and_then(|v| v.get("site")).is_some();
    let buttons: Vec<_> = [
        Some(("Save JSON", Action::Save)),
        live.then_some(("Phase diagram…", Action::Diagram)),
        has_site.then_some(("Show site in Atlas", Action::Site)),
        Some(("Done", Action::Done)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let response = unsafe {
        let heading = if live {
            "Whole-rock phase assemblages"
        } else if metabasite {
            "Acebuches amphibolite assemblages"
        } else if coupled {
            "Coupled burial and exhumation"
        } else if whole_rock {
            "Glen Roy whole-rock assemblages"
        } else {
            "Metamorphic pressure–temperature path"
        };
        let dialog = super::alert(heading, title);
        for &(button, _) in &buttons {
            send!(dialog, "addButtonWithTitle:" => Obj, string(button) => Obj);
        }
        let list_height = if whole_rock {
            200.0
        } else {
            ((count as f64) * 21.0 + 10.0).clamp(72.0, 124.0)
        };
        let container_frame = Rect::new(0.0, 0.0, WIDTH, HEIGHT + list_height + 10.0);
        let diagram_frame = Rect::new(0.0, list_height + 10.0, WIDTH, HEIGHT);
        let container =
            send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, container_frame => Rect);
        let diagram = send!(allocation(cls), "initWithFrame:" => Obj, diagram_frame => Rect);
        let list_frame = Rect::new(0.0, 0.0, WIDTH, list_height);
        let scroll =
            send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, list_frame => Rect);
        let text =
            send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, list_frame => Rect);
        send!(text, "setEditable:" => (), false => bool);
        send!(text, "setFont:" => (), font(13.0, 0.15) => Obj);
        send!(text, "setString:" => (), string(waypoints.trim()) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        send!(container, "addSubview:" => (), scroll => Obj);
        send!(container, "addSubview:" => (), diagram => Obj);
        send!(dialog, "setAccessoryView:" => (), container => Obj);
        let response = send!(dialog, "runModal" => isize);
        for object in [text, scroll, diagram, container, dialog] {
            release(object);
        }
        response
    };
    PLOT.with_borrow_mut(|stored| *stored = None);
    buttons
        .get((response - 1000) as usize)
        .map_or(Action::Done, |&(_, action)| action)
}
