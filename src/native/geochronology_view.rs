use super::ffi::{
    Color, Obj, Painter, Point, Rect, Sel, Size, allocation, class, register, release, selector,
    send, string,
};
use super::{alert, experiment_notice, with_modal, yes};
use crate::{
    experiment::field,
    geochronology,
    json::Value,
    project::study::{rows, text},
};

const SIZE: Rect = Rect {
    origin: Point { x: 0.0, y: 0.0 },
    size: Size {
        width: 656.0,
        height: 286.0,
    },
};
const GRID: Rect = Rect {
    origin: Point { x: 65.0, y: 29.0 },
    size: Size {
        width: 570.0,
        height: 162.0,
    },
};
const INK: Color = Color::rgb(230, 238, 245);
const PALETTE: [Color; 8] = [
    Color::rgb(101, 223, 205),
    Color::rgb(248, 179, 111),
    Color::rgb(156, 181, 252),
    Color::rgb(238, 155, 201),
    Color::rgb(228, 223, 131),
    Color::rgb(184, 149, 231),
    Color::rgb(150, 224, 135),
    Color::rgb(255, 151, 150),
];

pub(super) struct Plot {
    result: Value,
    isotope: bool,
    age: [f64; 2],
    ordinate: [f64; 2],
}

fn num(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::number).unwrap_or(0.0)
}

impl Plot {
    fn point(&self, x: f64, y: f64) -> Point {
        let [young, old] = self.age;
        let [bottom, top] = self.ordinate;
        Point {
            x: GRID.x() + GRID.w() * (x - young) / (old - young),
            y: GRID.bottom() - GRID.h() * (y - bottom) / (top - bottom),
        }
    }

    fn timeline(&self, painter: &Painter) {
        for unit in rows(&self.result, "timescale_intervals") {
            let boundary = |key| {
                unit.get(key)
                    .map_or(0.0, |b| num(b, "age_ma"))
                    .clamp(self.age[0], self.age[1])
            };
            let left = self.point(boundary("younger"), 0.0).x;
            let right = self.point(boundary("older"), 0.0).x;
            let y = if text(unit, "rank") == Some("Period") {
                220.0
            } else {
                239.0
            };
            let span = Rect::new(left, y, right - left, 17.0);
            let hex = text(unit, "color")
                .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
                .unwrap_or(0x9aabbd);
            painter.fill(
                span,
                Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8),
            );
            if span.w() >= 71.0 {
                painter.clip(span, || {
                    painter.centered(
                        text(unit, "name").unwrap_or_default(),
                        span,
                        10.0,
                        0.4,
                        Color::rgb(16, 26, 38),
                    )
                });
            }
        }
        if rows(&self.result, "timescale_intervals").is_empty() {
            painter.title(
                "No ICS period or epoch bands in this age range",
                65.0,
                221.0,
                10.0,
                0.0,
                INK,
            );
        } else {
            painter.title("ICS · periods and epochs", 65.0, 260.0, 10.0, 0.0, INK);
        }
    }

    fn paint(&self, painter: &Painter) {
        painter.rounded(SIZE, 8.0, Color::rgb(21, 29, 39), None);
        painter.title(
            if self.isotope {
                "εHf(t)"
            } else {
                "Age density (Ma⁻¹)"
            },
            14.0,
            8.0,
            11.0,
            0.4,
            INK,
        );
        for i in 0..=5 {
            let tick = i as f64 / 5.0;
            let x = self.age[0] + tick * (self.age[1] - self.age[0]);
            let y = self.ordinate[0] + tick * (self.ordinate[1] - self.ordinate[0]);
            let at = self.point(x, y);
            let grid_color = Color(196, 213, 231, 48);
            painter.line(
                Point {
                    x: at.x,
                    y: GRID.y(),
                },
                Point {
                    x: at.x,
                    y: GRID.bottom(),
                },
                grid_color,
                0.7,
            );
            painter.line(
                Point {
                    x: GRID.x(),
                    y: at.y,
                },
                Point {
                    x: GRID.right(),
                    y: at.y,
                },
                grid_color,
                0.7,
            );
            painter.centered(
                &format!("{x:.2}"),
                Rect::new(at.x - 28.0, 191.0, 56.0, 15.0),
                10.0,
                0.2,
                INK,
            );
            let label = if self.isotope {
                format!("{y:.1}")
            } else {
                format!("{y:.2e}")
            };
            painter.centered(
                &label,
                Rect::new(5.0, at.y - 7.0, 58.0, 14.0),
                10.0,
                0.2,
                INK,
            );
        }
        painter.centered(
            "Age (Ma)",
            Rect::new(GRID.x(), 204.0, GRID.w(), 13.0),
            11.0,
            0.4,
            INK,
        );
        if self.isotope {
            for spot in rows(&self.result, "spots") {
                let age = num(spot, "age_ma");
                let eps = num(spot, "epsilon_hf_t");
                let dx = num(spot, "age_2sigma_ma");
                let dy = num(spot, "epsilon_hf_t_2sigma");
                painter.line(
                    self.point(age - dx, eps),
                    self.point(age + dx, eps),
                    PALETTE[0],
                    1.0,
                );
                painter.line(
                    self.point(age, eps - dy),
                    self.point(age, eps + dy),
                    PALETTE[0],
                    1.0,
                );
                painter.circle(self.point(age, eps), 3.2, PALETTE[0], None);
            }
            painter.title(
                "Bars show available analytical 2σ errors",
                65.0,
                230.0,
                11.0,
                0.0,
                INK,
            );
        } else {
            let ages = rows(&self.result, "grid_age_ma");
            for (i, series) in rows(&self.result, "samples").iter().enumerate() {
                let color = PALETTE[i % PALETTE.len()];
                painter.path(
                    ages.iter()
                        .zip(rows(series, "kde_per_ma"))
                        .map(|(x, y)| Some(self.point(x.number()?, y.number()?))),
                    color,
                    1.65,
                );
                let name = text(series, "id").unwrap_or_default();
                let x = 152.0 + (i % 4) as f64 * 121.0;
                let y = 4.0 + (i / 4) as f64 * 12.0;
                painter.clip(Rect::new(x, y, 118.0, 13.0), || {
                    painter.title(name, x, y, 10.0, 0.3, color)
                });
            }
            self.timeline(painter);
        }
    }
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| {
        views
            .geochronology
            .read(|plot| plot.paint(&Painter::current()))
    });
}

pub(super) fn review(receipt: &Value) -> Result<(), String> {
    let isotope = text(receipt, "format") == Some(geochronology::LUHF);
    let result = field(receipt, "result")?;
    let (age, ordinate) = if isotope {
        let bounds = |key: &str, error: &str, margin: f64| {
            let (lo, hi) = rows(result, "spots").iter().fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(lo, hi), spot| {
                    let value = num(spot, key);
                    let spread = num(spot, error);
                    (lo.min(value - spread), hi.max(value + spread))
                },
            );
            let padding = ((hi - lo) * 0.05).max(margin);
            [lo - padding, hi + padding]
        };
        (
            bounds("age_ma", "age_2sigma_ma", 0.5),
            bounds("epsilon_hf_t", "epsilon_hf_t_2sigma", 0.1),
        )
    } else {
        let x = rows(result, "grid_age_ma");
        let high = rows(result, "samples")
            .iter()
            .flat_map(|sample| rows(sample, "kde_per_ma"))
            .filter_map(Value::number)
            .fold(0.0, f64::max)
            .max(1e-12);
        (
            [
                x.first()
                    .and_then(Value::number)
                    .ok_or("Missing age grid.")?,
                x.last()
                    .and_then(Value::number)
                    .ok_or("Missing age grid.")?,
            ],
            [0.0, high * 1.05],
        )
    };
    let plot = Plot {
        result: result.clone(),
        isotope,
        age,
        ordinate,
    };
    unsafe {
        let mut kind = class(c"PalikoiGeochronologyChart");
        if kind.is_null() {
            kind = register(
                c"PalikoiGeochronologyChart",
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
        let heading = if isotope {
            "Lu–Hf isotope evolution"
        } else {
            "Age distributions"
        };
        let description = if isotope {
            "Initial isotopic composition at each reported crystallization age."
        } else {
            "Adaptive Gaussian kernel densities on a common age grid."
        };
        let dialog = alert(heading, description);
        let view = send!(allocation(kind), "initWithFrame:" => Obj, SIZE => Rect);
        let chart_label = if isotope {
            format!(
                "Epsilon hafnium versus age, {} analyses, {:.1} to {:.1} Ma",
                rows(result, "spots").len(),
                age[0],
                age[1],
            )
        } else {
            format!(
                "Age density and ICS timeline, {} samples, {:.1} to {:.1} Ma",
                rows(result, "samples").len(),
                age[0],
                age[1],
            )
        };
        send!(view, "setAccessibilityElement:" => (), true => bool);
        send!(view, "setAccessibilityRole:" => (), string("AXImage") => Obj);
        send!(view, "setAccessibilityLabel:" => (), string(&chart_label) => Obj);
        send!(dialog, "setAccessoryView:" => (), view => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        let outcome = with_modal(|views| {
            views.geochronology.present(plot, || {
                if let Some(directory) = std::env::var_os("PALIKOI_QA_CHART_CAPTURE") {
                    send!(dialog, "layout" => ());
                    let name = if isotope {
                        "luhf-evolution.png"
                    } else {
                        "age-distributions.png"
                    };
                    let path = std::path::PathBuf::from(directory).join(name);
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

pub(super) fn summary(receipt: &Value) {
    let Ok(result) = field(receipt, "result") else {
        return;
    };
    if text(receipt, "format") == Some(geochronology::SUMMARY) {
        let statistics = result.get("statistics").unwrap_or(&Value::Null);
        let detail = statistics
            .get("mean_age_ma")
            .and_then(Value::number)
            .map_or_else(
                || "No selected observations carry positive analytical uncertainties.".to_owned(),
                |mean| {
                    format!(
                        "{mean:.4} ± {:.4} Ma (internal 2σ)",
                        num(statistics, "internal_2sigma_ma")
                    )
                },
            );
        experiment_notice("Weighted mean age", &detail);
    } else {
        experiment_notice(
            "U–Pb concordia",
            "The imported receipt was replayed. The saved JSON contains the ratios, intercepts and regression diagnostics.",
        );
    }
}
