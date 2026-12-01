use super::ffi::{
    Color, Obj, Painter, Point, Rect, Sel, allocation, class, font, register, release, selector,
    send, string,
};
use super::yes;
use crate::aluminosilicate::{Equilibrium, PHASES};
use crate::json::Value;
use crate::metamorphic::{MAX_P, MAX_T, MIN_P, MIN_T};
use std::cell::RefCell;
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

thread_local! {
    static PATH: RefCell<Vec<Sample>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    let painter = Painter::current();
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
    PATH.with_borrow(|path| {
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
    });
}

pub(super) fn show(result: &Value, title: &str) -> isize {
    let Some(Value::Array(frames)) = result.get("frames") else {
        return 1002;
    };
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
    PATH.with_borrow_mut(|stored| *stored = path);
    let mut cls = class(c"MantlumeMetamorphicChart");
    if cls.is_null() {
        cls = register(
            c"MantlumeMetamorphicChart",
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
    let response = unsafe {
        let dialog = super::alert("Metamorphic pressure–temperature path", title);
        for button in ["Save JSON", "Show site in Atlas", "Done"] {
            send!(dialog, "addButtonWithTitle:" => Obj, string(button) => Obj);
        }
        let list_height = ((count as f64) * 21.0 + 10.0).clamp(72.0, 124.0);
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
    PATH.with_borrow_mut(Vec::clear);
    response
}
