use super::ffi::{
    Color, Obj, Painter, Point, Rect, Sel, allocation, class, register, release, selector, send,
    string,
};
use super::{alert, with_modal, yes};
use crate::{
    experiment::{field, number},
    json::Value,
    project::study::{rows, text},
    stratigraphy::age_depth,
};

const SIZE: Rect = Rect {
    origin: Point { x: 0.0, y: 0.0 },
    size: super::ffi::Size {
        width: 656.0,
        height: 313.0,
    },
};
const AXES: Rect = Rect {
    origin: Point { x: 78.0, y: 47.0 },
    size: super::ffi::Size {
        width: 547.0,
        height: 203.0,
    },
};
const LABEL: Color = Color::rgb(221, 231, 242);
const MID: Color = Color::rgb(105, 227, 204);
const RANGE: Color = Color::rgb(145, 176, 212);
const TOTAL: Color = Color::rgb(245, 183, 115);
const FLEXURE: Color = Color::rgb(213, 165, 229);
const GRID: Color = Color::rgb(61, 76, 92);

struct Series {
    name: &'static str,
    color: Color,
    points: Vec<[f64; 2]>,
    width: f64,
}

pub(super) struct Chart {
    age_depth: bool,
    curves: Vec<Series>,
    x: [f64; 2],
    y: [f64; 2],
}

fn quantile(value: &Value, key: &str, index: usize) -> Result<f64, String> {
    rows(value, key)
        .get(index)
        .and_then(Value::number)
        .ok_or_else(|| format!("Missing chart value {key}."))
}

impl Chart {
    fn read(receipt: &Value) -> Result<Self, String> {
        let age_depth = text(receipt, "format") == Some(age_depth::FORMAT);
        let result = field(receipt, "result")?;
        let mut curves = Vec::new();
        let mut add = |name, color, width, points: Vec<[f64; 2]>| {
            curves.push(Series {
                name,
                color,
                points,
                width,
            });
        };
        if age_depth {
            let envelope = rows(result, "age_depth_envelope");
            for (index, name, color, width) in [
                (0, "2.5th percentile", RANGE, 1.0),
                (2, "97.5th percentile", RANGE, 1.0),
                (1, "Median", MID, 2.2),
            ] {
                add(
                    name,
                    color,
                    width,
                    envelope
                        .iter()
                        .map(|value| {
                            Ok([
                                quantile(value, "ages_025_50_975_ma", index)?,
                                number(value, "depth_m")?,
                            ])
                        })
                        .collect::<Result<_, String>>()?,
                );
            }
        } else {
            let frames = rows(result, "frames");
            for (index, name) in [(0, "Paleowater lower bound"), (1, "Paleowater upper bound")] {
                add(
                    name,
                    RANGE,
                    1.0,
                    frames
                        .iter()
                        .map(|value| {
                            Ok([
                                number(value, "age_ma")?,
                                quantile(value, "paleowater_depth_bracket_m", index)?,
                            ])
                        })
                        .collect::<Result<_, String>>()?,
                );
            }
            for (key, name, color) in [
                ("total_subsidence_m", "Total", TOTAL),
                ("airy_tectonic_subsidence_m", "Airy tectonic", MID),
                (
                    "flexural_tectonic_subsidence_m",
                    "Flexural tectonic",
                    FLEXURE,
                ),
            ] {
                let points: Vec<_> = frames
                    .iter()
                    .filter_map(|value| {
                        Some([value.get("age_ma")?.number()?, value.get(key)?.number()?])
                    })
                    .collect();
                if !points.is_empty() {
                    add(name, color, 2.2, points);
                }
            }
        }
        let bounds = |index: usize, minimum_padding: f64| {
            let (lo, hi) = curves
                .iter()
                .flat_map(|line| &line.points)
                .map(|point| point[index])
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                });
            let pad = ((hi - lo) * 0.05).max(minimum_padding);
            [lo - pad, hi + pad]
        };
        let mut x = bounds(0, 0.1);
        let y = bounds(1, 1.0);
        if !x[0].is_finite() || !y[1].is_finite() {
            return Err("The saved receipt has no points to plot.".into());
        }
        x[0] = x[0].max(0.0);
        Ok(Self {
            age_depth,
            curves,
            x,
            y,
        })
    }

    fn coordinate(&self, [age, depth]: [f64; 2]) -> Point {
        Point {
            x: AXES.x() + AXES.w() * (self.x[1] - age) / (self.x[1] - self.x[0]),
            y: AXES.y() + AXES.h() * (depth - self.y[0]) / (self.y[1] - self.y[0]),
        }
    }

    fn draw(&self, painter: &Painter) {
        painter.rounded(SIZE, 8.0, Color::rgb(21, 29, 39), None);
        let ordinate = if self.age_depth {
            "Measured depth (m)"
        } else {
            "Subsidence (m)"
        };
        painter.title(ordinate, 18.0, 15.0, 13.0, 0.4, LABEL);
        for step in 0..=5 {
            let ratio = f64::from(step) / 5.0;
            let depth = self.y[0] + ratio * (self.y[1] - self.y[0]);
            let age = self.x[1] - ratio * (self.x[1] - self.x[0]);
            let point = self.coordinate([age, depth]);
            painter.line(
                Point {
                    x: AXES.x(),
                    ..point
                },
                Point {
                    x: AXES.right(),
                    ..point
                },
                GRID,
                1.0,
            );
            painter.line(
                Point {
                    y: AXES.y(),
                    ..point
                },
                Point {
                    y: AXES.bottom(),
                    ..point
                },
                GRID,
                1.0,
            );
            painter.title(
                &format!("{depth:.0}"),
                18.0,
                point.y - 5.0,
                11.0,
                0.0,
                LABEL,
            );
            painter.title(
                &format!("{age:.2}"),
                point.x - 12.0,
                AXES.bottom() + 6.0,
                11.0,
                0.0,
                LABEL,
            );
        }
        painter.centered(
            "Age (Ma)",
            Rect::new(AXES.x(), 272.0, AXES.w(), 14.0),
            11.0,
            0.0,
            LABEL,
        );
        for (index, curve) in self.curves.iter().enumerate() {
            painter.path(
                curve
                    .points
                    .iter()
                    .map(|point| Some(self.coordinate(*point))),
                curve.color,
                curve.width,
            );
            if let [point] = curve.points.as_slice() {
                painter.circle(self.coordinate(*point), 3.0, curve.color, None);
            }
            painter.title(
                curve.name,
                16.0 + index as f64 * 126.0,
                294.0,
                10.0,
                0.0,
                curve.color,
            );
        }
    }
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| views.basin.read(|chart| chart.draw(&Painter::current())));
}

pub(super) fn review(receipt: &Value) -> Result<(), String> {
    let chart = Chart::read(receipt)?;
    let (heading, details, capture_name) = if chart.age_depth {
        (
            "Borehole age–depth",
            "Posterior sediment age and its 95% credible interval.",
            "basin-age-depth.png",
        )
    } else {
        (
            "Basin subsidence",
            "Decompacted subsidence history and paleowater-depth uncertainty.",
            "basin-subsidence.png",
        )
    };
    let description = format!("{heading}, {:.2} to {:.2} Ma", chart.x[0], chart.x[1]);
    unsafe {
        let mut kind = class(c"PalikoiBasinChart");
        if kind.is_null() {
            kind = register(
                c"PalikoiBasinChart",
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
        let dialog = alert(heading, details);
        let view = send!(allocation(kind), "initWithFrame:" => Obj, SIZE => Rect);
        send!(view, "setAccessibilityElement:" => (), true => bool);
        send!(view, "setAccessibilityRole:" => (), string("AXImage") => Obj);
        send!(view, "setAccessibilityLabel:" => (), string(&description) => Obj);
        send!(dialog, "setAccessoryView:" => (), view => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        let outcome = with_modal(|views| {
            views.basin.present(chart, || {
                if let Some(directory) = std::env::var_os("PALIKOI_QA_CHART_CAPTURE") {
                    send!(dialog, "layout" => ());
                    let path = std::path::PathBuf::from(directory).join(capture_name);
                    if !super::app::capture(view, &path) {
                        eprintln!("Could not capture the chart at {}.", path.display());
                    }
                }
                send!(dialog, "runModal" => isize)
            })
        });
        release(view);
        release(dialog);
        outcome.map(|_| ())
    }
}
