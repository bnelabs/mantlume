use super::ffi::{
    Color, Obj, Painter, Point, Rect, Sel, allocation, class, register, release, selector, send,
    string,
};
use super::{alert, with_modal, yes};
use crate::{
    experiment::{field, number},
    json::Value,
    project::study::{rows, text},
    structural,
};

const SIZE: Rect = Rect {
    origin: Point { x: 0.0, y: 0.0 },
    size: super::ffi::Size {
        width: 560.0,
        height: 410.0,
    },
};
const CENTER_X: f64 = 205.0;
const CENTER_Y: f64 = 195.0;
const RADIUS: f64 = 148.0;
const LABEL: Color = Color::rgb(221, 231, 242);
const NET: Color = Color::rgb(61, 76, 92);
const POLE: Color = Color::rgb(105, 227, 204);
const PLANE: Color = Color::rgb(145, 176, 212);
const BETA: Color = Color::rgb(245, 183, 115);
const MEAN: Color = Color::rgb(213, 165, 229);

pub(super) struct Chart {
    title: String,
    subtitle: String,
    points: Vec<(f64, f64)>,
    arcs: Vec<Vec<(f64, f64)>>,
    beta: Option<(f64, f64)>,
    mean: Option<(f64, f64)>,
    summary_lines: Vec<String>,
}

fn net_point(x: f64, y: f64) -> Point {
    Point {
        x: CENTER_X + RADIUS * x,
        y: CENTER_Y - RADIUS * y,
    }
}

fn schmidt_lower(strike_deg: f64, dip_deg: f64) -> Vec<(f64, f64)> {
    let s = strike_deg.to_radians();
    let d = dip_deg.to_radians();
    let us = [s.cos(), s.sin(), 0.0];
    let ud = [-s.sin() * d.cos(), s.cos() * d.cos(), d.sin()];
    (0..=32)
        .map(|k| {
            let a = (k as f64 / 32.0) * std::f64::consts::PI;
            let (ca, sa) = (a.cos(), a.sin());
            let vn = us[0] * ca + ud[0] * sa;
            let ve = us[1] * ca + ud[1] * sa;
            let vd = (us[2] * ca + ud[2] * sa).abs();
            let scale = 1.0 / (1.0 + vd).sqrt();
            (ve * scale, vn * scale)
        })
        .collect()
}

impl Chart {
    fn read(receipt: &Value) -> Result<Self, String> {
        let fmt = text(receipt, "format").unwrap_or("");
        let result = field(receipt, "result")?;
        if fmt == structural::PALEOSTRESS_FORMAT {
            let phase = field(result, "primary_phase")?;
            let phi = number(phase, "shape_ratio_phi")?;
            let rms = number(phase, "rms_angular_misfit_deg")?;
            let regime = text(phase, "regime").unwrap_or("stress-tensor");
            let s1 = rows(phase, "sigma1_trend_plunge");
            let s2 = rows(phase, "sigma2_trend_plunge");
            let s3 = rows(phase, "sigma3_trend_plunge");
            let mut points = Vec::new();
            let mut arcs = Vec::new();
            for row in rows(phase, "data") {
                if let (Ok(st), Ok(dp)) = (number(row, "strike_deg"), number(row, "dip_deg")) {
                    arcs.push(schmidt_lower(st, dp));
                    let v = structural::plane_to_pole(st, dp);
                    let scale = 1.0 / (1.0 + v.2.abs()).sqrt();
                    points.push((v.1 * scale, v.0 * scale));
                }
            }
            let axis_xy = |tp: &[Value]| -> Option<(f64, f64)> {
                let tr = tp.first()?.number()?;
                let pl = tp.get(1)?.number()?;
                let v = structural::line_to_vec(tr, pl);
                let scale = 1.0 / (1.0 + v.2.abs()).sqrt();
                Some((v.1 * scale, v.0 * scale))
            };
            return Ok(Self {
                title: "Paleostress tensor inversion".into(),
                subtitle: format!("Schmidt lower hemisphere · {regime}"),
                points,
                arcs,
                beta: axis_xy(s1),
                mean: axis_xy(s3),
                summary_lines: vec![
                    format!("Regime: {regime}"),
                    format!("Phi = {phi:.3}"),
                    format!("RMS misfit = {rms:.2} deg"),
                    format!(
                        "sigma1: {:.1} / {:.1}",
                        s1.first().and_then(Value::number).unwrap_or(0.0),
                        s1.get(1).and_then(Value::number).unwrap_or(0.0)
                    ),
                    format!(
                        "sigma2: {:.1} / {:.1}",
                        s2.first().and_then(Value::number).unwrap_or(0.0),
                        s2.get(1).and_then(Value::number).unwrap_or(0.0)
                    ),
                    format!(
                        "sigma3: {:.1} / {:.1}",
                        s3.first().and_then(Value::number).unwrap_or(0.0),
                        s3.get(1).and_then(Value::number).unwrap_or(0.0)
                    ),
                ],
            });
        }

        let proj = text(result, "projection").unwrap_or("schmidt");
        let hemi = text(result, "hemisphere").unwrap_or("lower");
        let count = number(result, "count").unwrap_or(0.0) as usize;
        let bingham = field(result, "bingham")?;
        let evals = rows(bingham, "eigenvalues");
        let beta_tp = rows(bingham, "beta_fold_axis_trend_plunge");
        let vollmer = field(result, "vollmer_pgr")?;
        let fisher = field(result, "fisher")?;

        let mut points = Vec::new();
        let mut arcs = Vec::new();
        for row in rows(result, "projected_points") {
            if let (Ok(x), Ok(y)) = (number(row, "x"), number(row, "y")) {
                points.push((x, y));
            }
            if let (Ok(st), Ok(dp)) = (number(row, "strike_deg"), number(row, "dip_deg")) {
                arcs.push(schmidt_lower(st, dp));
            }
        }
        let line_xy = |tr: f64, pl: f64| -> (f64, f64) {
            let v = structural::line_to_vec(tr, pl);
            let scale = 1.0 / (1.0 + v.2.abs()).sqrt();
            (v.1 * scale, v.0 * scale)
        };
        let beta = beta_tp
            .first()
            .and_then(Value::number)
            .zip(beta_tp.get(1).and_then(Value::number))
            .map(|(t, p)| line_xy(t, p));
        let mean = number(fisher, "mean_trend_deg")
            .ok()
            .zip(number(fisher, "mean_plunge_deg").ok())
            .map(|(t, p)| line_xy(t, p));

        Ok(Self {
            title: "Structural fabric stereonet".into(),
            subtitle: format!("{proj} equal-area · {hemi} hemisphere (n={count})"),
            points,
            arcs,
            beta,
            mean,
            summary_lines: vec![
                format!("Samples: n = {count}"),
                format!(
                    "Fabric: {}",
                    text(vollmer, "classification").unwrap_or("mixed")
                ),
                format!(
                    "P={:.2}  G={:.2}  R={:.2}",
                    number(vollmer, "point").unwrap_or(0.0),
                    number(vollmer, "girdle").unwrap_or(0.0),
                    number(vollmer, "random").unwrap_or(0.0)
                ),
                format!(
                    "lambda: {:.2}, {:.2}, {:.2}",
                    evals.first().and_then(Value::number).unwrap_or(0.0),
                    evals.get(1).and_then(Value::number).unwrap_or(0.0),
                    evals.get(2).and_then(Value::number).unwrap_or(0.0)
                ),
                format!(
                    "beta: {:.1} / {:.1}",
                    beta_tp.first().and_then(Value::number).unwrap_or(0.0),
                    beta_tp.get(1).and_then(Value::number).unwrap_or(0.0)
                ),
                format!(
                    "Fisher a95: {}",
                    fisher
                        .get("alpha_95_deg")
                        .and_then(Value::number)
                        .map_or_else(|| "n/a".into(), |a| format!("{a:.2} deg"))
                ),
            ],
        })
    }

    fn draw(&self, painter: &Painter) {
        let primitive: Vec<Option<Point>> = (0..=72)
            .map(|k| {
                let a = (k as f64 / 72.0) * std::f64::consts::TAU;
                Some(net_point(a.cos(), a.sin()))
            })
            .collect();
        painter.path(primitive, LABEL, 1.5);
        painter.path(
            [Some(net_point(-1.0, 0.0)), Some(net_point(1.0, 0.0))],
            NET,
            0.9,
        );
        painter.path(
            [Some(net_point(0.0, -1.0)), Some(net_point(0.0, 1.0))],
            NET,
            0.9,
        );

        for arc in &self.arcs {
            painter.path(arc.iter().map(|&(x, y)| Some(net_point(x, y))), PLANE, 0.9);
        }
        for &(x, y) in &self.points {
            painter.circle(net_point(x, y), 3.2, POLE, None);
        }
        if let Some((bx, by)) = self.beta {
            painter.circle(net_point(bx, by), 5.0, BETA, Some(LABEL));
        }
        if let Some((mx, my)) = self.mean {
            painter.circle(net_point(mx, my), 4.5, MEAN, Some(LABEL));
        }

        painter.title(
            "N",
            CENTER_X - 4.0,
            CENTER_Y - RADIUS - 18.0,
            11.0,
            0.0,
            LABEL,
        );
        painter.title(
            "S",
            CENTER_X - 4.0,
            CENTER_Y + RADIUS + 4.0,
            11.0,
            0.0,
            LABEL,
        );
        painter.title(
            "E",
            CENTER_X + RADIUS + 7.0,
            CENTER_Y - 7.0,
            11.0,
            0.0,
            LABEL,
        );
        painter.title(
            "W",
            CENTER_X - RADIUS - 18.0,
            CENTER_Y - 7.0,
            11.0,
            0.0,
            LABEL,
        );

        painter.centered(
            &self.subtitle,
            Rect::new(20.0, CENTER_Y + RADIUS + 24.0, 370.0, 16.0),
            10.5,
            0.0,
            LABEL,
        );
        for (i, line) in self.summary_lines.iter().enumerate() {
            painter.title(line, 384.0, 56.0 + i as f64 * 24.0, 11.0, 0.0, LABEL);
        }
    }
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| {
        views
            .structural
            .read(|chart| chart.draw(&Painter::current()))
    });
}

pub(super) fn open_reference() {
    let mut planes = Vec::new();
    for dip in [-70.0_f64, -40.0, -10.0, 20.0, 50.0, 80.0] {
        let (strike, d) = if dip >= 0.0 {
            (0.0, dip)
        } else {
            (180.0, -dip)
        };
        planes.push(Value::object([
            ("strike_deg", strike.into()),
            ("dip_deg", d.into()),
        ]));
    }
    let req = Value::object([
        (
            "source",
            "Built-in cylindrical fold stereonet preview".into(),
        ),
        ("projection", "schmidt".into()),
        ("hemisphere", "lower".into()),
        ("planes", Value::Array(planes)),
    ]);
    match structural::analyze_fabric(&req) {
        Ok(receipt) => {
            if let Err(err) = review(&receipt) {
                super::experiment_notice("Structural fabric stereonet", &err);
            }
        }
        Err(err) => super::experiment_notice("Structural fabric stereonet", &err),
    }
}

pub(super) fn review(receipt: &Value) -> Result<(), String> {
    let chart = Chart::read(receipt)?;
    let heading = chart.title.clone();
    let details = chart.subtitle.clone();
    unsafe {
        let mut kind = class(c"PalikoiStereonetView");
        if kind.is_null() {
            kind = register(
                c"PalikoiStereonetView",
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
        let dialog = alert(&heading, &details);
        let view = send!(allocation(kind), "initWithFrame:" => Obj, SIZE => Rect);
        send!(view, "setAccessibilityElement:" => (), true => bool);
        send!(view, "setAccessibilityRole:" => (), string("AXImage") => Obj);
        send!(view, "setAccessibilityLabel:" => (), string(&details) => Obj);
        send!(view, "setAccessibilityHelp:" => (), string("Equal-area Schmidt stereonet and principal fabric orientation plot.") => Obj);
        send!(dialog, "setAccessoryView:" => (), view => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        let outcome = with_modal(|views| {
            views.structural.present(chart, || {
                if let Some(directory) = std::env::var_os("PALIKOI_QA_CHART_CAPTURE") {
                    send!(dialog, "layout" => ());
                    let path = std::path::PathBuf::from(directory).join("structural-stereonet.png");
                    if !super::app::capture(view, &path) {
                        eprintln!("Could not capture the stereonet at {}.", path.display());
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
