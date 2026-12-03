//! Shared interactive Core Graphics charts and accessible native controls.

mod data;

use super::{
    APP,
    app::{capture, redraw, yes},
    dialogs::{experiment_notice, panel_path},
    ffi::{
        Color, NIL, Obj, Painter, Point, Rect, Sel, allocation, class, register, release,
        rust_string, selector, send, string,
    },
};
use crate::{export::atomic_write, json::Value};
pub(super) use data::supports;
use data::{Chart, Sample};
use std::{fmt::Write as _, io::Write as _};

const BLUES: [(u8, u8, u8); 8] = [
    (0, 114, 178),
    (213, 94, 0),
    (0, 131, 100),
    (170, 73, 127),
    (86, 138, 175),
    (167, 123, 0),
    (107, 88, 167),
    (100, 110, 115),
];
const DARK: [(u8, u8, u8); 8] = [
    (95, 187, 241),
    (245, 144, 97),
    (100, 221, 181),
    (232, 148, 195),
    (139, 192, 224),
    (238, 207, 112),
    (193, 174, 248),
    (174, 192, 196),
];

pub(super) struct Panel {
    target: Obj,
    window: Obj,
    canvas: Obj,
    chooser: Obj,
    status: Obj,
    charts: Vec<Chart>,
    active: usize,
    selected: Option<f64>,
    hover: Option<Point>,
    drag: Option<(Point, Point)>,
    zoom: Option<[f64; 2]>,
    dark: bool,
}

impl Drop for Panel {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn bounds(view: Obj) -> Rect {
    unsafe { send!(view,"bounds" => Rect) }
}

fn plot(bounds: Rect) -> Rect {
    Rect::new(
        91.,
        89.,
        (bounds.w() - 121.).max(80.),
        (bounds.h() - 144.).max(80.),
    )
}

fn interval(samples: impl Iterator<Item = f64>, margin: f64) -> [f64; 2] {
    let (lo, hi) = samples.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (v.min(lo), v.max(hi))
    });
    let pad = ((hi - lo) * margin).max(if hi == lo {
        hi.abs().max(1.) * 0.04
    } else {
        0.0
    });
    if lo.is_finite() {
        [lo - pad, hi + pad]
    } else {
        [0., 1.]
    }
}

struct Scale {
    x: [f64; 2],
    y: [f64; 2],
    plot: Rect,
}
impl Scale {
    fn position(&self, x: f64, y: f64) -> Point {
        Point {
            x: self.plot.x() + self.plot.w() * (x - self.x[0]) / (self.x[1] - self.x[0]),
            y: self.plot.bottom() - self.plot.h() * (y - self.y[0]) / (self.y[1] - self.y[0]),
        }
    }

    fn x_value(&self, x: f64) -> f64 {
        self.x[0] + (self.x[1] - self.x[0]) * ((x - self.plot.x()) / self.plot.w()).clamp(0., 1.)
    }
}

impl Panel {
    fn chart(&self) -> &Chart {
        &self.charts[self.active]
    }

    fn scale(&self, plot: Rect) -> Scale {
        let chart = self.chart();
        let all = interval(
            chart
                .samples()
                .map(|row| row.x)
                .chain(chart.horizontal_bars.then_some(0.0)),
            0.02,
        );
        let x = self.zoom.unwrap_or(all);
        let within = [x[0], x[1]];
        let y = interval(
            chart
                .samples()
                .filter(|row| (within[0]..=within[1]).contains(&row.x))
                .flat_map(|p| [p.y - p.error.unwrap_or(0.), p.y + p.error.unwrap_or(0.)]),
            0.08,
        );
        Scale { x, y, plot }
    }

    fn cursor(&self, x: f64) -> Option<(&str, &Sample)> {
        self.chart()
            .series
            .iter()
            .flat_map(|series| {
                series
                    .samples
                    .iter()
                    .map(|row| (series.title.as_str(), row))
            })
            .min_by(|(_, a), (_, b)| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
    }

    fn nearby(&self, scale: &Scale, point: Point) -> Option<(&str, &Sample)> {
        if !scale.plot.contains(point) {
            return None;
        }
        let distance = |p: &Sample| {
            let q = scale.position(p.x, p.y);
            (q.x - point.x).hypot(q.y - point.y)
        };
        self.chart()
            .series
            .iter()
            .flat_map(|series| {
                series
                    .samples
                    .iter()
                    .map(|row| (series.title.as_str(), row))
            })
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
    }

    fn message(&self) -> String {
        let scale = self.scale(plot(bounds(self.canvas)));
        let selected = self
            .hover
            .and_then(|p| self.nearby(&scale, p))
            .or_else(|| self.selected.and_then(|x| self.cursor(x)));
        let Some((name, row)) = selected else {
            return "Select a point or step through values. Drag to zoom and double-click to reset.".into();
        };
        let uncertainty = row
            .error
            .map_or(String::new(), |v| format!(" ± {}", tick(v)));
        let linked = self
            .selected
            .filter(|x| self.hover.is_none() && *x != row.x)
            .map_or(String::new(), |x| {
                format!("Linked cursor · {} {} · nearest ", self.chart().x, tick(x))
            });
        format!(
            "{linked}{} · {} · {} {} · {} {}{}",
            row.id,
            name,
            self.chart().x,
            tick(row.x),
            self.chart().y,
            tick(row.y),
            uncertainty
        )
    }

    fn move_cursor(&mut self, direction: isize) {
        let chart = self.chart();
        let mut values: Vec<_> = chart.samples().map(|sample| sample.x).collect();
        values.sort_by(f64::total_cmp);
        values.dedup();
        let next = match self.selected {
            Some(x) if direction < 0 => values.partition_point(|v| *v < x).saturating_sub(1),
            Some(x) => values.partition_point(|v| *v <= x),
            None => 0,
        };
        self.selected = values.get(next).or_else(|| values.last()).copied();
        self.hover = None;
    }

    fn colors(&self) -> (Color, Color, Color) {
        if self.dark {
            (
                Color::rgb(20, 30, 42),
                Color::rgb(235, 242, 249),
                Color::rgb(66, 84, 102),
            )
        } else {
            (
                Color::rgb(249, 251, 253),
                Color::rgb(21, 36, 50),
                Color::rgb(206, 218, 229),
            )
        }
    }

    fn series_color(&self, index: usize) -> (u8, u8, u8) {
        if self.dark {
            DARK[index % DARK.len()]
        } else {
            BLUES[index % BLUES.len()]
        }
    }

    fn paint(&self, bounds: Rect) {
        let painter = Painter::current();
        let (background, ink, grid) = self.colors();
        painter.fill(bounds, background);
        let chart = self.chart();
        let area = plot(bounds);
        let scale = self.scale(area);
        painter.title(&chart.title, 26., 20., 22., 0.4, ink);
        painter.title(chart.y, area.x(), area.y() - 34., 12., 0., ink);
        for i in 0..=4 {
            let u = f64::from(i) / 4.0;
            let x = area.x() + u * area.w();
            let y = area.bottom() - u * area.h();
            painter.line(
                Point { x, y: area.y() },
                Point {
                    x,
                    y: area.bottom(),
                },
                grid,
                0.8,
            );
            painter.line(
                Point { x: area.x(), y },
                Point { x: area.right(), y },
                grid,
                0.8,
            );
            painter.title(
                &tick(scale.y[0] + u * (scale.y[1] - scale.y[0])),
                11.,
                y - 7.,
                11.,
                0.,
                ink,
            );
            painter.centered(
                &tick(scale.x[0] + u * (scale.x[1] - scale.x[0])),
                Rect::new(x - 48., area.bottom() + 6., 96., 18.),
                11.,
                0.,
                ink,
            );
        }
        painter.centered(
            chart.x,
            Rect::new(area.x(), area.bottom() + 27., area.w(), 22.),
            12.,
            0.2,
            ink,
        );
        painter.clip(area, || {
            for (younger, older, band, color) in &chart.age_bands {
                let x = scale.position(*younger, scale.y[0]).x;
                let width = scale.position(*older, scale.y[0]).x - x;
                painter.fill(
                    Rect::new(x, area.bottom() - 17., width, 17.),
                    Color((color >> 16) as u8, (color >> 8) as u8, *color as u8, 140),
                );
                if width > 65.0 {
                    painter.title(band, x + 4., area.bottom() - 15., 10., 0., ink);
                }
            }
            for (index, series) in chart.series.iter().enumerate() {
                let (r, g, b) = self.series_color(index);
                let color = Color::rgb(r, g, b);
                if series.connected {
                    painter.path(
                        series
                            .samples
                            .iter()
                            .map(|row| Some(scale.position(row.x, row.y))),
                        color,
                        1.8,
                    );
                }
                for row in &series.samples {
                    let at = scale.position(row.x, row.y);
                    if chart.horizontal_bars {
                        painter.line(scale.position(0.0, row.y), at, color, 5.5);
                    }
                    if let Some(error) = row.error {
                        painter.line(
                            scale.position(row.x, row.y - error),
                            scale.position(row.x, row.y + error),
                            color,
                            1.1,
                        );
                    }
                    if series.samples.len() <= 2000 {
                        painter.circle(at, if series.connected { 2.1 } else { 3.1 }, color, None);
                    }
                }
            }
            if let Some(x) = self.selected {
                let x = scale.position(x, scale.y[0]).x;
                painter.line(
                    Point { x, y: area.y() },
                    Point {
                        x,
                        y: area.bottom(),
                    },
                    ink,
                    1.2,
                );
            }
            if let Some(p) = self.hover.filter(|p| area.contains(*p)) {
                painter.line(
                    Point {
                        x: p.x,
                        y: area.y(),
                    },
                    Point {
                        x: p.x,
                        y: area.bottom(),
                    },
                    grid,
                    1.6,
                );
                painter.line(
                    Point {
                        x: area.x(),
                        y: p.y,
                    },
                    Point {
                        x: area.right(),
                        y: p.y,
                    },
                    grid,
                    1.6,
                );
            }
            if let Some((a, b)) = self.drag {
                painter.fill(
                    Rect::new(a.x.min(b.x), area.y(), (b.x - a.x).abs(), area.h()),
                    Color(68, 155, 222, 62),
                );
            }
        });
        let slot = area.w() / chart.series.len().clamp(1, 5) as f64;
        for (index, series) in chart.series.iter().take(5).enumerate() {
            let (r, g, b) = self.series_color(index);
            let x = area.x() + slot * index as f64;
            painter.circle(
                Point {
                    x: x + 4.,
                    y: area.y() - 9.,
                },
                3.,
                Color::rgb(r, g, b),
                None,
            );
            painter.clip(Rect::new(x + 12., area.y() - 16., slot - 14., 17.), || {
                painter.title(&series.title, x + 12., area.y() - 16., 10.5, 0., ink);
            });
        }
    }

    fn svg(&self) -> String {
        let plot = Rect::new(96., 65., 748., 369.);
        let scale = self.scale(plot);
        let chart = self.chart();
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 900 505\" width=\"900\" height=\"505\" font-family=\"Arial\"><title>{}</title><rect width=\"900\" height=\"505\" fill=\"white\"/><text x=\"96\" y=\"30\" font-size=\"21\">{}</text><text x=\"96\" y=\"54\" font-size=\"12\">{}</text><defs><clipPath id=\"plot\"><rect x=\"96\" y=\"65\" width=\"748\" height=\"369\"/></clipPath></defs>",
            escape(&chart.title),
            escape(&chart.title),
            escape(chart.y)
        );
        for i in 0..=4 {
            let u = f64::from(i) / 4.0;
            let x = plot.x() + u * plot.w();
            let y = plot.bottom() - u * plot.h();
            let _ = write!(
                svg,
                "<path d=\"M{x} 65V434 M96 {y}H844\" stroke=\"#d8e1e9\"/><text x=\"89\" y=\"{}\" text-anchor=\"end\" font-size=\"11\">{}</text><text x=\"{x}\" y=\"452\" text-anchor=\"middle\" font-size=\"11\">{}</text>",
                y + 4.,
                tick(scale.y[0] + u * (scale.y[1] - scale.y[0])),
                tick(scale.x[0] + u * (scale.x[1] - scale.x[0]))
            );
        }
        let _ = write!(
            svg,
            "<text x=\"450\" y=\"480\" text-anchor=\"middle\" font-size=\"13\">{}</text><g clip-path=\"url(#plot)\">",
            escape(chart.x)
        );
        for (index, series) in chart.series.iter().enumerate() {
            let (r, g, b) = BLUES[index % BLUES.len()];
            let _ = write!(
                svg,
                "<g stroke=\"#{r:02x}{g:02x}{b:02x}\" fill=\"#{r:02x}{g:02x}{b:02x}\"><title>{}</title>",
                escape(&series.title)
            );
            if series.connected {
                let mut points = String::new();
                for row in &series.samples {
                    let p = scale.position(row.x, row.y);
                    let _ = write!(points, "{:.3},{:.3} ", p.x, p.y);
                }
                let _ = write!(
                    svg,
                    "<polyline fill=\"none\" stroke-width=\"1.6\" points=\"{points}\"/>"
                );
            }
            for row in &series.samples {
                let p = scale.position(row.x, row.y);
                if chart.horizontal_bars {
                    let start = scale.position(0.0, row.y);
                    let _ = write!(
                        svg,
                        "<path d=\"M{} {:.3}H{:.3}\" stroke-width=\"5\"/>",
                        start.x, p.y, p.x
                    );
                }
                if let Some(e) = row.error {
                    let a = scale.position(row.x, row.y - e);
                    let b = scale.position(row.x, row.y + e);
                    let _ = write!(svg, "<path d=\"M{} {:.3}V{:.3}\"/>", a.x, a.y, b.y);
                }
                let _ = write!(svg, "<circle cx=\"{:.3}\" cy=\"{:.3}\" r=\"2\"/>", p.x, p.y);
            }
            svg.push_str("</g>");
        }
        svg.push_str("</g></svg>");
        svg
    }

    fn csv(&self) -> String {
        let chart = self.chart();
        let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut csv = format!(
            "series,record,{},{},y_uncertainty\n",
            quote(chart.x),
            quote(chart.y)
        );
        for series in &chart.series {
            for row in &series.samples {
                let error = row.error.map_or(String::new(), |value| value.to_string());
                let _ = writeln!(
                    csv,
                    "{},{},{},{},{}",
                    quote(&series.title),
                    quote(&row.id),
                    row.x,
                    row.y,
                    error
                );
            }
        }
        csv
    }
}

fn tick(number: f64) -> String {
    let size = number.abs();
    if size != 0.0 && !(0.001..10000.0).contains(&size) {
        format!("{number:.2e}")
    } else {
        format!("{number:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn update(change: impl FnOnce(&mut Panel)) {
    let snapshot = APP.with(|app| {
        let mut current = app.chart_view.try_borrow_mut().ok()?;
        let panel = current.as_mut()?;
        change(panel);
        Some((panel.canvas, panel.status, panel.message()))
    });
    if let Some((canvas, label, message)) = snapshot {
        unsafe {
            send!(label,"setStringValue:"=>(),string(&message)=>Obj);
            send!(canvas,"setAccessibilityValue:"=>(),string(&message)=>Obj);
        }
        redraw(canvas);
    }
}

extern "C" fn draw(view: Obj, _: Sel, _: Rect) {
    APP.with(|app| {
        if let Ok(state) = app.chart_view.try_borrow()
            && let Some(panel) = state.as_ref()
        {
            panel.paint(bounds(view));
        }
    });
}

fn local(view: Obj, event: Obj) -> Point {
    unsafe {
        let p = send!(event,"locationInWindow"=>Point);
        send!(view,"convertPoint:fromView:"=>Point,p=>Point,NIL=>Obj)
    }
}
extern "C" fn moved(view: Obj, _: Sel, event: Obj) {
    update(|panel| panel.hover = Some(local(view, event)));
}
extern "C" fn exited(_: Obj, _: Sel, _: Obj) {
    update(|panel| panel.hover = None);
}

extern "C" fn down(view: Obj, _: Sel, event: Obj) {
    let p = local(view, event);
    let clicks = unsafe { send!(event,"clickCount"=>isize) };
    update(|panel| {
        let area = plot(bounds(view));
        if clicks > 1 {
            panel.zoom = None;
            panel.drag = None;
        } else if area.contains(p) {
            panel.drag = Some((p, p));
            panel.hover = None;
        }
    });
}
extern "C" fn dragged(view: Obj, _: Sel, event: Obj) {
    let p = local(view, event);
    update(|panel| {
        if let Some((_, end)) = &mut panel.drag {
            *end = p;
        }
    });
}
extern "C" fn up(view: Obj, _: Sel, event: Obj) {
    let p = local(view, event);
    update(|panel| {
        if let Some((start, _)) = panel.drag.take() {
            let scale = panel.scale(plot(bounds(view)));
            if (start.x - p.x).abs() >= 9. {
                panel.zoom = Some([
                    scale.x_value(start.x.min(p.x)),
                    scale.x_value(start.x.max(p.x)),
                ]);
            } else {
                panel.selected = panel.nearby(&scale, p).map(|(_, row)| row.x);
            }
        }
    });
}

extern "C" fn key(view: Obj, _: Sel, event: Obj) {
    let characters = unsafe { rust_string(send!(event, "charactersIgnoringModifiers" => Obj)) };
    match characters.as_str() {
        "\u{f702}" => update(|panel| panel.move_cursor(-1)),
        "\u{f703}" => update(|panel| panel.move_cursor(1)),
        "\u{1b}" => unsafe {
            let window = send!(view,"window"=>Obj);
            send!(window,"close"=>());
        },
        "\t" => unsafe {
            let window = send!(view,"window"=>Obj);
            send!(window,"selectNextKeyView:"=>(),view=>Obj);
        },
        "0" => update(|panel| panel.zoom = None),
        _ => {}
    }
}

extern "C" fn choose(_: Obj, _: Sel, sender: Obj) {
    let index = unsafe { send!(sender,"indexOfSelectedItem"=>isize) };
    update(|panel| {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        if let Some(chart) = panel.charts.get(index) {
            if chart.linked != panel.chart().linked {
                panel.selected = None;
                panel.zoom = None;
            }
            panel.active = index;
            panel.hover = None;
        }
    });
}

fn export_chart(kind: isize) {
    let extension = match kind {
        4 => "svg",
        5 => "png",
        _ => "csv",
    };
    let data = APP.with(|app| {
        let current = app.chart_view.try_borrow().ok()?;
        let panel = current.as_ref()?;
        let bytes = match kind {
            4 => panel.svg(),
            5 => String::new(),
            _ => panel.csv(),
        };
        Some((panel.canvas, bytes))
    });
    let Some((canvas, data)) = data else {
        return;
    };
    let save = unsafe {
        let panel = send!(class(c"NSSavePanel"),"savePanel"=>Obj);
        send!(panel,"setNameFieldStringValue:"=>(),string(&format!("Palikoi chart.{extension}"))=>Obj);
        panel
    };
    if let Some(path) = panel_path(save) {
        let result = if kind == 5 {
            capture(canvas, &path)
                .then_some(())
                .ok_or_else(|| "Could not save the PNG chart.".into())
        } else {
            atomic_write(&path, |file| file.write_all(data.as_bytes()))
                .map_err(|error| error.to_string())
        };
        if let Err(error) = result {
            experiment_notice("Export chart", &error);
        }
    }
}

extern "C" fn action(_: Obj, _: Sel, sender: Obj) {
    let code = unsafe { send!(sender,"tag"=>isize) };
    match code {
        -1 | 1 => update(|panel| panel.move_cursor(code)),
        2 => update(|panel| {
            panel.zoom = None;
            panel.hover = None;
        }),
        3 => update(|panel| panel.dark = !panel.dark),
        4..=6 => export_chart(code),
        _ => {}
    }
}

impl Panel {
    fn new(charts: Vec<Chart>, title: &str) -> Self {
        let target_class = register(
            c"PalikoiScientificChartActions",
            class(c"NSObject"),
            &[
                (selector("act:\0"), action as *const (), c"v@:@"),
                (selector("chooseChart:\0"), choose as *const (), c"v@:@"),
            ],
        );
        let chart_class = register(
            c"PalikoiScientificChart",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), yes as *const (), c"B@:"),
                (
                    selector("acceptsFirstResponder\0"),
                    yes as *const (),
                    c"B@:",
                ),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
                (selector("mouseMoved:\0"), moved as *const (), c"v@:@"),
                (selector("mouseExited:\0"), exited as *const (), c"v@:@"),
                (selector("mouseDown:\0"), down as *const (), c"v@:@"),
                (selector("mouseDragged:\0"), dragged as *const (), c"v@:@"),
                (selector("mouseUp:\0"), up as *const (), c"v@:@"),
                (selector("keyDown:\0"), key as *const (), c"v@:@"),
            ],
        );
        unsafe {
            let target = send!(allocation(target_class),"init"=>Obj);
            let window = send!(allocation(class(c"NSWindow")),"initWithContentRect:styleMask:backing:defer:"=>Obj,
                Rect::new(0.,0.,940.,630.)=>Rect,15usize=>usize,2usize=>usize,false=>bool);
            send!(window,"setReleasedWhenClosed:"=>(),false=>bool);
            send!(window,"setTitle:"=>(),string(title)=>Obj);
            send!(window,"setMinSize:"=>(),super::ffi::Size{width:890.,height:540.}=>super::ffi::Size);
            let content = send!(window,"contentView"=>Obj);
            let canvas = send!(allocation(chart_class),"initWithFrame:"=>Obj,Rect::new(0.,82.,940.,545.)=>Rect);
            send!(canvas,"setAutoresizingMask:"=>(),18usize=>usize);
            send!(canvas,"setAccessibilityElement:"=>(),true=>bool);
            send!(canvas,"setAccessibilityRole:"=>(),string("AXGroup")=>Obj);
            send!(canvas,"setAccessibilityLabel:"=>(),string("Scientific plot. Left and right arrows step through values.")=>Obj);
            let tracking = send!(allocation(class(c"NSTrackingArea")),"initWithRect:options:owner:userInfo:"=>Obj,
                bounds(canvas)=>Rect,1usize|2|0x20|0x200=>usize,canvas=>Obj,NIL=>Obj);
            send!(canvas,"addTrackingArea:"=>(),tracking=>Obj);
            release(tracking);
            send!(content,"addSubview:"=>(),canvas=>Obj);
            release(canvas);
            let chooser = send!(allocation(class(c"NSPopUpButton")),"initWithFrame:pullsDown:"=>Obj,
                Rect::new(17.,49.,312.,30.)=>Rect,false=>bool);
            send!(chooser,"setAccessibilityLabel:"=>(),string("Chart quantity")=>Obj);
            for chart in &charts {
                send!(chooser,"addItemWithTitle:"=>(),string(&chart.title)=>Obj);
            }
            send!(chooser,"setTarget:"=>(),target=>Obj);
            send!(chooser,"setAction:"=>(),selector("chooseChart:\0")=>Sel);
            send!(content,"addSubview:"=>(),chooser=>Obj);
            release(chooser);
            for (title, index, x, width) in [
                ("Previous", -1, 340., 83.),
                ("Next", 1, 423., 65.),
                ("Reset zoom", 2, 494., 96.),
                ("Theme", 3, 595., 68.),
                ("SVG", 4, 685., 67.),
                ("PNG", 5, 756., 66.),
                ("CSV", 6, 827., 68.),
            ] {
                let button = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                    string(title)=>Obj,target=>Obj,selector("act:\0")=>Sel);
                send!(button,"setFrame:"=>(),Rect::new(x,49.,width,28.)=>Rect);
                send!(button,"setTag:"=>(),index=>isize);
                if index >= 4 {
                    send!(button,"setAccessibilityLabel:"=>(),string(&format!("Export plot {title}"))=>Obj);
                }
                send!(content,"addSubview:"=>(),button=>Obj);
            }
            let status = send!(class(c"NSTextField"),"labelWithString:"=>Obj,string("")=>Obj);
            send!(status,"setFrame:"=>(),Rect::new(22.,14.,897.,25.)=>Rect);
            send!(status,"setAutoresizingMask:"=>(),2usize=>usize);
            send!(status,"setAccessibilityLabel:"=>(),string("Selected chart value and uncertainty")=>Obj);
            send!(content,"addSubview:"=>(),status=>Obj);
            send!(window,"center"=>());
            Self {
                target,
                window,
                canvas,
                chooser,
                status,
                charts,
                active: 0,
                selected: None,
                hover: None,
                drag: None,
                zoom: None,
                dark: false,
            }
        }
    }
}

fn show(charts: Vec<Chart>, title: &str) -> Result<(), String> {
    let panel = Panel::new(charts, title);
    let (window, canvas, chooser) = (panel.window, panel.canvas, panel.chooser);
    let old = APP.with(|app| app.chart_view.replace(Some(panel)));
    if let Some(old) = old {
        unsafe {
            send!(old.window,"close"=>());
        }
    }
    unsafe {
        send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        let _ = send!(window,"makeFirstResponder:"=>bool,chooser=>Obj);
    }
    redraw(canvas);
    update(|_| {});
    Ok(())
}

pub(super) fn review(receipt: &Value) -> Result<(), String> {
    show(data::from_receipt(receipt)?, "Scientific charts")
}

pub(super) fn map_samples(points: Vec<(f64, f64, String)>) -> Result<(), String> {
    if points.is_empty() {
        return Err("No valid geographic points are available in this preview.".into());
    }
    let mut chart = Chart::new(
        "Source coordinate preview",
        "Longitude (° east)",
        "Latitude (° north)",
        "coordinate",
    );
    chart.push(
        "Source coordinates",
        points
            .into_iter()
            .map(|(x, y, id)| Sample {
                x,
                y,
                id,
                error: None,
            })
            .collect(),
        false,
    );
    show(vec![chart], "Source coordinate preview")
}
