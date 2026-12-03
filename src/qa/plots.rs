//! Deterministic SVG diagnostics from a data quality report.

use crate::{
    experiment::{field, label},
    json::Value,
};
use std::{collections::BTreeSet, fmt::Write as _};

const BLUE: &str = "#0072B2";
const ORANGE: &str = "#E69F00";
const GREEN: &str = "#009E73";
const RED: &str = "#D55E00";
const MAGENTA: &str = "#CC79A7";
const GREY: &str = "#D9DEE4";

type Rect = (f64, f64, f64, f64);

fn escaped(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            ch if ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') => "�".into(),
            ch => ch.to_string(),
        })
        .collect()
}

struct Svg(String);

impl Svg {
    fn new(width: usize, height: usize, title: &str) -> Self {
        let mut svg = Self(format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img"><title>{}</title><rect width="100%" height="100%" fill="#ffffff"/>"##,
            escaped(title)
        ));
        svg.label((30.0, 34.0), title, 20, "start");
        svg
    }
    fn label(&mut self, (x, y): (f64, f64), text: &str, size: usize, anchor: &str) {
        let _ = write!(
            &mut self.0,
            r##"<text x="{x:.2}" y="{y:.2}" font-family="system-ui, sans-serif" font-size="{size}" fill="#202b35" text-anchor="{anchor}">{}</text>"##,
            escaped(text)
        );
    }
    fn rect(&mut self, (x, y, w, h): Rect, fill: &str) {
        let _ = write!(
            &mut self.0,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="{fill}"/>"#
        );
    }
    fn line(&mut self, (x, y): (f64, f64), (a, b): (f64, f64), color: &str) {
        let _ = write!(
            &mut self.0,
            r#"<path d="M {x:.2} {y:.2} L {a:.2} {b:.2}" stroke="{color}" fill="none"/>"#
        );
    }
    fn dot(&mut self, (x, y): (f64, f64), fill: &str, title: &str, marked: bool) {
        let title = escaped(title);
        if marked {
            let _ = write!(
                &mut self.0,
                r#"<path d="M {x:.2} {:.2} l 4 8 h -8 z" fill="{fill}"><title>{title}</title></path>"#,
                y - 4.0
            );
        } else {
            let _ = write!(
                &mut self.0,
                r#"<circle cx="{x:.2}" cy="{y:.2}" r="3.7" fill="{fill}"><title>{title}</title></circle>"#
            );
        }
    }
    fn legend(&mut self, x: f64, y: f64, entries: &[(&str, &str)]) {
        let mut left = x;
        for (name, color) in entries {
            self.rect((left, y - 10.0, 10.0, 10.0), color);
            self.label((left + 15.0, y), name, 12, "start");
            left += 28.0 + name.chars().count() as f64 * 6.4;
        }
    }
    fn finish(self) -> String {
        self.0 + "</svg>\n"
    }
    fn sample(&mut self, row: Option<u64>, render: impl FnOnce(&mut Self)) {
        if let Some(row) = row {
            let _ = write!(self.0, r#"<g data-source-row="{row}">"#);
        }
        render(self);
        if row.is_some() {
            self.0.push_str("</g>");
        }
    }
}

fn array<'a>(object: &'a Value, name: &str) -> &'a [Value] {
    match object.get(name) {
        Some(Value::Array(rows)) => rows,
        _ => &[],
    }
}

fn name(value: &Value) -> String {
    value
        .get("sample_id")
        .and_then(Value::text)
        .filter(|name| !name.is_empty())
        .map_or_else(
            || {
                format!(
                    "Row {}",
                    value.get("source_row").and_then(Value::u64).unwrap_or(0)
                )
            },
            str::to_owned,
        )
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key)?.number().filter(|v| v.is_finite())
}

fn range(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
        (lo.min(value), hi.max(value))
    });
    if !lo.is_finite() {
        return (0.0, 1.0);
    }
    let padding = ((hi - lo) * 0.06).max(lo.abs() * 1e-10).max(1e-12);
    (lo - padding, hi + padding)
}

struct Axis {
    rect: Rect,
    x: (f64, f64),
    y: (f64, f64),
}

impl Axis {
    fn pixel(&self, x: f64, y: f64) -> (f64, f64) {
        let (left, top, width, height) = self.rect;
        (
            left + (x - self.x.0) / (self.x.1 - self.x.0) * width,
            top + height - (y - self.y.0) / (self.y.1 - self.y.0) * height,
        )
    }

    fn draw(&self, svg: &mut Svg, x_name: &str, y_name: &str) {
        let (left, top, width, height) = self.rect;
        for index in 0..=4 {
            let share = f64::from(index) * 0.25;
            let x = left + width * share;
            let y = top + height * (1.0 - share);
            svg.line((x, top), (x, top + height), "#e2e7ec");
            svg.line((left, y), (left + width, y), "#e2e7ec");
            let tick =
                |limits: (f64, f64)| format!("{:.3}", limits.0 + (limits.1 - limits.0) * share);
            svg.label((x, top + height + 18.0), &tick(self.x), 10, "middle");
            svg.label((left - 4.0, y + 4.0), &tick(self.y), 10, "end");
        }
        svg.line(
            (left, top + height),
            (left + width, top + height),
            "#75808c",
        );
        svg.label(
            (left + width * 0.5, top + height + 37.0),
            x_name,
            12,
            "middle",
        );
        svg.label((left, top - 10.0), y_name, 12, "start");
    }
}

fn histogram(svg: &mut Svg, data: &[Value], rect: Rect, band: (f64, f64), title: &str) {
    let values: Vec<_> = data
        .iter()
        .filter_map(|row| number(row, "value").map(|value| (value, row)))
        .collect();
    if values.is_empty() {
        svg.label(
            (rect.0, rect.1 + 25.0),
            &format!("{title} · no comparable observations"),
            14,
            "start",
        );
        return;
    }
    let x = range(
        values
            .iter()
            .map(|(value, _)| *value)
            .chain([band.0, band.1]),
    );
    let mut bins = [0_u32; 16];
    let (lo, hi) = x;
    let step = (hi - lo) / bins.len() as f64;
    for &(value, _) in &values {
        bins[(((value - lo) / step) as usize).min(15)] += 1;
    }
    let largest = bins.into_iter().max().unwrap_or(1);
    let axis = Axis {
        rect,
        x,
        y: (0.0, f64::from(largest) + 0.5),
    };
    let (left, _) = axis.pixel(band.0, 0.0);
    let (right, _) = axis.pixel(band.1, 0.0);
    svg.rect((left, rect.1, right - left, rect.3), "#d9f0e6");
    axis.draw(svg, title, "Count");
    for (index, count) in bins.into_iter().enumerate() {
        let (x, y) = axis.pixel(lo + index as f64 * step, f64::from(count));
        let (next, floor) = axis.pixel(lo + (index + 1) as f64 * step, 0.0);
        svg.rect((x + 1.0, y, (next - x - 2.0).max(1.0), floor - y), BLUE);
    }
    let flagged: Vec<_> = values
        .iter()
        .filter(|(value, _)| !(band.0..=band.1).contains(value))
        .collect();
    for &(value, row) in &flagged {
        svg.sample(row.get("source_row").and_then(Value::u64), |svg| {
            svg.dot(
                axis.pixel(*value, f64::from(largest) + 0.2),
                RED,
                &name(row),
                true,
            );
        });
    }
    let labels = flagged
        .iter()
        .take(8)
        .map(|(_, row)| name(row))
        .collect::<Vec<_>>()
        .join(", ");
    if !labels.is_empty() {
        svg.label(
            (rect.0, rect.1 + rect.3 + 56.0),
            &format!("Flagged · {labels}"),
            11,
            "start",
        );
    }
}

fn closure(report: &Value) -> String {
    let mut svg = Svg::new(1040, 395, "Analytical closure and charge balance");
    histogram(
        &mut svg,
        array(report, "oxide_totals"),
        (65.0, 80.0, 425.0, 217.0),
        (98.0, 102.0),
        "Oxide total (wt%)",
    );
    histogram(
        &mut svg,
        array(report, "charge_balance_percent"),
        (586.0, 80.0, 414.0, 217.0),
        (-5.0, 5.0),
        "Charge balance error (%)",
    );
    svg.legend(
        65.0,
        380.0,
        &[
            ("Screening interval", "#d9f0e6"),
            ("Observations", BLUE),
            ("Flagged", RED),
        ],
    );
    svg.finish()
}

fn missingness(report: &Value) -> String {
    let columns = array(report, "columns");
    let rows = array(report, "matrix");
    let (width, height) = (columns.len().min(32), rows.len().min(120));
    let mut svg = Svg::new(
        1040,
        190 + height * 14,
        "Data completeness and detection limits",
    );
    let dx = 880.0 / width.max(1) as f64;
    for (column, value) in columns.iter().take(width).enumerate() {
        let name = value.get("analyte").and_then(Value::text).unwrap_or("");
        let x = 137.0 + column as f64 * dx;
        let _ = write!(
            &mut svg.0,
            r#"<text x="{x:.2}" y="100" transform="rotate(-45 {x:.2} 100)" font-family="system-ui, sans-serif" font-size="10">{}</text>"#,
            escaped(name)
        );
    }
    for (index, row) in rows.iter().take(height).enumerate() {
        let y = 105.0 + index as f64 * 14.0;
        let sample = name(row);
        svg.sample(row.get("source_row").and_then(Value::u64), |svg| {
            svg.label(
                (124.0, y + 10.0),
                &sample.chars().take(21).collect::<String>(),
                10,
                "end",
            );
            let states = row.get("states").and_then(Value::text).unwrap_or("");
            for (column, state) in states.chars().take(width).enumerate() {
                let fill = match state {
                    'O' => BLUE,
                    'C' => ORANGE,
                    'I' => RED,
                    _ => GREY,
                };
                let x = 132.0 + column as f64 * dx;
                let _ = write!(
                    &mut svg.0,
                    r#"<rect x="{x:.2}" y="{y:.2}" width="{:.2}" height="13" fill="{fill}"><title>{}</title></rect>"#,
                    dx - 1.0,
                    escaped(&sample)
                );
            }
        });
    }
    svg.legend(
        135.0,
        137.0 + height as f64 * 14.0,
        &[
            ("Observed", BLUE),
            ("Censored", ORANGE),
            ("Missing", GREY),
            ("Invalid", RED),
        ],
    );
    if width < columns.len() || height < rows.len() {
        svg.label(
            (135.0, 161.0 + height as f64 * 14.0),
            &format!(
                "Showing {height} of {} rows and {width} of {} columns",
                rows.len(),
                columns.len()
            ),
            12,
            "start",
        );
    }
    svg.finish()
}

struct Marker {
    x: f64,
    y: f64,
    label: String,
    color: &'static str,
    emphasized: bool,
    source_row: Option<u64>,
}

fn scatter(svg: &mut Svg, data: &[Marker], rect: Rect, axes: (&str, &str)) -> Option<Axis> {
    if data.is_empty() {
        svg.label(
            (rect.0, rect.1 + 23.0),
            "No comparable observations",
            14,
            "start",
        );
        return None;
    }
    let axis = Axis {
        rect,
        x: range(data.iter().map(|point| point.x)),
        y: range(data.iter().map(|point| point.y)),
    };
    axis.draw(svg, axes.0, axes.1);
    for marker in data {
        let at = axis.pixel(marker.x, marker.y);
        svg.sample(marker.source_row, |svg| {
            svg.dot(at, marker.color, &marker.label, marker.emphasized);
        });
    }
    for marker in data.iter().filter(|marker| marker.emphasized).take(8) {
        let at = axis.pixel(marker.x, marker.y);
        svg.label((at.0 + 5.0, at.1 - 6.0), &marker.label, 10, "start");
    }
    Some(axis)
}

fn markers(rows: &[Value], axes: (&str, &str), flagged: &BTreeSet<u64>) -> Vec<Marker> {
    rows.iter()
        .filter_map(|row| {
            let x = number(row, axes.0)?;
            let y = number(row, axes.1)?;
            let emphasize = row.get("outlier") == Some(&Value::Bool(true))
                || row
                    .get("source_row")
                    .and_then(Value::u64)
                    .is_some_and(|index| flagged.contains(&index));
            Some(Marker {
                x,
                y,
                label: name(row),
                color: if emphasize { RED } else { BLUE },
                emphasized: emphasize,
                source_row: row.get("source_row").and_then(Value::u64),
            })
        })
        .collect()
}

fn composition(report: &Value) -> String {
    let mut svg = Svg::new(1040, 440, "Compositional diagnostics");
    svg.label((65.0, 69.0), "Centered log-ratio PCA", 15, "start");
    svg.label((585.0, 69.0), "Robust Mahalanobis Q–Q", 15, "start");
    let positions = markers(array(report, "scores"), ("pc1", "pc2"), &BTreeSet::new());
    if let Some(axis) = scatter(
        &mut svg,
        &positions,
        (65.0, 105.0, 425.0, 237.0),
        ("PC1", "PC2"),
    ) {
        let origin = axis.pixel(0.0, 0.0);
        let normal = array(report, "loadings")
            .iter()
            .filter_map(|row| {
                Some((
                    number(row, "pc1")?,
                    number(row, "pc2")?,
                    row.get("analyte")?.text()?,
                ))
            })
            .collect::<Vec<_>>();
        let length = normal
            .iter()
            .map(|&(x, y, _)| x.hypot(y))
            .fold(1e-12_f64, f64::max);
        let scale = (axis.x.1 - axis.x.0).min(axis.y.1 - axis.y.0) * 0.24 / length;
        for (x, y, name) in normal {
            let at = axis.pixel(x * scale, y * scale);
            svg.line(origin, at, GREEN);
            svg.label((at.0 + 4.0, at.1), name, 10, "start");
        }
    }
    let qq = markers(
        array(report, "qq"),
        ("expected", "observed"),
        &BTreeSet::new(),
    );
    if let Some(axis) = scatter(
        &mut svg,
        &qq,
        (585.0, 105.0, 412.0, 237.0),
        ("Expected χ²", "Observed distance²"),
    ) {
        let lower = axis.x.0.max(axis.y.0);
        let upper = axis.x.1.min(axis.y.1);
        if upper > lower {
            svg.line(axis.pixel(lower, lower), axis.pixel(upper, upper), GREEN);
        }
    }
    svg.legend(
        65.0,
        418.0,
        &[
            ("Sample", BLUE),
            ("Screened outlier", RED),
            ("Loading or reference", GREEN),
        ],
    );
    svg.finish()
}

fn bivariate_markers(
    data: &[Value],
    y: &str,
    status_fields: [(&str, &str); 2],
    flagged: &BTreeSet<u64>,
) -> Vec<Marker> {
    let mut markers = markers(data, ("sio2_wt_percent", y), flagged);
    for (marker, row) in markers.iter_mut().zip(data) {
        let mut bounds = Vec::new();
        for (key, name) in status_fields {
            match row.get(key).and_then(Value::text) {
                Some("upper-bound") => bounds.push(format!("{name} below bound")),
                Some("lower-bound") => bounds.push(format!("{name} above bound")),
                _ => {}
            }
        }
        if !bounds.is_empty() {
            marker.color = ORANGE;
            marker.emphasized = true;
            marker.label = format!("{} · {}", marker.label, bounds.join(", "));
        }
    }
    markers
}

fn screening(report: &Value, flagged: &BTreeSet<u64>) -> String {
    let harker = bivariate_markers(
        array(report, "harker"),
        "mgo_wt_percent",
        [("sio2_status", "SiO₂"), ("mgo_status", "MgO")],
        flagged,
    );
    let tas = bivariate_markers(
        array(report, "tas"),
        "alkalis_wt_percent",
        [("sio2_status", "SiO₂"), ("alkalis_status", "Na₂O + K₂O")],
        flagged,
    );
    let pairs = array(report, "replicates");
    let analyte = pairs
        .first()
        .and_then(|row| row.get("analyte"))
        .and_then(Value::text)
        .unwrap_or("");
    let unit = pairs
        .first()
        .and_then(|row| row.get("unit"))
        .and_then(Value::text)
        .unwrap_or("source units");
    let duplicates = pairs
        .iter()
        .filter(|row| row.get("analyte").and_then(Value::text) == Some(analyte))
        .filter_map(|row| {
            let y = number(row, "rpd_percent")?;
            Some(Marker {
                x: number(row, "mean")?,
                y,
                label: row.get("id")?.text()?.into(),
                color: if y > 20.0 { RED } else { BLUE },
                emphasized: y > 20.0,
                source_row: array(row, "source_rows").first().and_then(Value::u64),
            })
        })
        .collect::<Vec<_>>();
    let panels = [
        (
            "Harker screening".to_owned(),
            "SiO₂ (wt%)".to_owned(),
            "MgO (wt%)",
            harker,
        ),
        (
            "Total alkalis versus silica".to_owned(),
            "SiO₂ (reported wt%)".to_owned(),
            "Na₂O + K₂O (reported wt%)",
            tas,
        ),
        (
            format!("Duplicate precision · {analyte}"),
            format!("Pair mean ({unit})"),
            "Relative difference (%)",
            duplicates,
        ),
    ];
    let mut visible = panels
        .iter()
        .filter(|panel| !panel.3.is_empty())
        .collect::<Vec<_>>();
    if visible.is_empty() {
        visible.push(&panels[0]);
    }
    let height = 100 + 318 * visible.len();
    let has_bounds = visible
        .iter()
        .any(|panel| panel.3.iter().any(|marker| marker.color == ORANGE));
    let mut svg = Svg::new(850, height, "Bivariate screening");
    for (index, (title, x, y, data)) in visible.into_iter().enumerate() {
        let top = 64.0 + index as f64 * 318.0;
        svg.label((78.0, top), title, 15, "start");
        scatter(
            &mut svg,
            data,
            (78.0, top + 30.0, 735.0, 212.0),
            (x.as_str(), y),
        );
    }
    let mut legend = vec![("Observed", BLUE), ("Flagged", RED)];
    if has_bounds {
        legend.push(("Censored at indicated bound", ORANGE));
    }
    svg.legend(78.0, height as f64 - 22.0, &legend);
    svg.finish()
}

fn spatial(report: &Value) -> String {
    let points: Vec<_> = array(report, "points")
        .iter()
        .filter_map(|row| {
            let state = row.get("status").and_then(Value::text).unwrap_or("");
            let color = match state {
                "map-contradiction" => RED,
                "duplicate" => MAGENTA,
                "quantized" => ORANGE,
                "null-island" | "outside-region" => "#222222",
                _ => BLUE,
            };
            Some(Marker {
                x: number(row, "longitude_deg")?,
                y: number(row, "latitude_deg")?,
                label: name(row),
                color,
                emphasized: color != BLUE,
                source_row: row.get("source_row").and_then(Value::u64),
            })
        })
        .collect();
    let mut svg = Svg::new(900, 470, "Spatial integrity");
    if let Some(axis) = scatter(
        &mut svg,
        &points,
        (90.0, 79.0, 770.0, 264.0),
        ("Longitude (° east)", "Latitude (° north)"),
    ) {
        let latitude = (axis.y.0 + axis.y.1) * 0.5;
        let metres_per_degree =
            number(report, "body_radius_m").unwrap_or(6_371_008.8) * std::f64::consts::PI / 180.0
                * latitude.to_radians().cos();
        let available = (axis.x.1 - axis.x.0) * metres_per_degree * 0.22;
        if available.is_finite() && available >= 1.0 {
            let length = 10.0_f64.powf(available.log10().floor());
            let x = axis.rect.0 + axis.rect.2 - 6.0;
            let y = 402.0;
            let pixels = length / metres_per_degree / (axis.x.1 - axis.x.0) * axis.rect.2;
            svg.line((x - pixels, y), (x, y), "#202b35");
            svg.label(
                (x, y - 8.0),
                &format!("{length:.0} m at midpoint latitude"),
                10,
                "end",
            );
        }
    }
    svg.legend(
        90.0,
        447.0,
        &[
            ("Valid", BLUE),
            ("Rounded grid", ORANGE),
            ("Near duplicate", MAGENTA),
            ("Mapped conflict", RED),
            ("Location flag", "#222222"),
        ],
    );
    svg.finish()
}

pub(super) fn render(report: &Value) -> Result<Vec<(&'static str, String)>, String> {
    if label(report, "format")? != super::FORMAT {
        return Err("Choose a Palikoi data quality report.".into());
    }
    let diagnostics = field(report, "diagnostics")?;
    let chemistry = field(diagnostics, "geochemistry")?;
    let flagged = array(report, "findings")
        .iter()
        .filter(|row| {
            matches!(
                row.get("severity").and_then(Value::text),
                Some("warning" | "blocker")
            )
        })
        .flat_map(|row| array(row, "affected_rows").iter().filter_map(Value::u64))
        .collect();
    Ok(vec![
        ("closure.svg", closure(chemistry)),
        (
            "missingness.svg",
            missingness(field(diagnostics, "completeness")?),
        ),
        (
            "composition.svg",
            composition(field(diagnostics, "outliers")?),
        ),
        ("screening.svg", screening(chemistry, &flagged)),
        ("spatial.svg", spatial(field(diagnostics, "spatial")?)),
    ])
}
