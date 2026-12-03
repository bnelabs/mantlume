//! Geological time, reconstructed latitude and analytical-age evidence on separate axes.

use super::{label, line};
use crate::{Result, number, text};
use craft_svg::write::SvgWriter;
use serde_json::Value;
use std::{collections::BTreeMap, fmt::Write};

pub(super) const TITLE: &str = "Geological history";
pub(super) const CAPTION: &str = "The ICS 2026/06 time strip uses nominal published boundaries. Modeled events and mapped age bounds are identified separately from apparent ages. Where supplied, EarthByte paleolatitude follows the present-day containing plate through the available routes. The analytical age panel shows reported 2σ intervals and descriptive Gaussian kernel estimates grouped by analytical method.";

const LEFT: f64 = 134.0;
const RIGHT: f64 = 850.0;
const BLUE: &str = "#0072b2";
const ORANGE: &str = "#d55e00";
const GREEN: &str = "#007a59";

pub(super) fn data(evidence: &Value) -> &Value {
    evidence
        .pointer("/study_area/geological_history")
        .unwrap_or(&evidence["geological_history"])
}

fn rows<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn point(svg: &mut SvgWriter, x: f64, y: f64, color: &str, description: &str) {
    svg.tag("circle")
        .attr("cx", x)
        .attr("cy", y)
        .attr("r", 3.6)
        .attr("fill", color)
        .open();
    svg.tag("title").text(description);
    svg.close();
}

fn trace(svg: &mut SvgWriter, path: &str, color: &str) {
    svg.tag("path")
        .attr("d", path)
        .attr("fill", "none")
        .attr("stroke", color)
        .attr("stroke-width", 1.8)
        .empty();
}

pub(super) fn render(evidence: &Value) -> Result<String> {
    let data = data(evidence);
    let old = number(data, "/older_ma")?;
    if old <= 0.0 {
        return Err("The geological history needs a positive age span.".into());
    }
    let x = |age: f64| RIGHT - age / old * (RIGHT - LEFT);
    let plate = &data["paleolatitude"]["reconstruction"];
    let has_plate = plate["points"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|p| p["reconstructed"]["latitude"].as_f64().is_some())
    });
    let mut analytical = BTreeMap::<&str, Vec<_>>::new();
    for row in rows(data, "events").filter(|row| row["kind"] == "measured apparent age") {
        if let (Some(id), Some(age)) = (row["id"].as_str(), row["age_ma"].as_f64()) {
            let method = row["method"].as_str().unwrap_or("Archived analytical ages");
            analytical.entry(method).or_default().push((
                id,
                age,
                row["uncertainty_2sigma_ma"].as_f64(),
            ));
        }
    }
    let height =
        236 + if has_plate { 142 } else { 0 } + if analytical.is_empty() { 0 } else { 206 };
    let mut svg = SvgWriter::new();
    svg.root()
        .attr("viewBox", format!("0 0 900 {height}"))
        .attr("width", 900)
        .attr("height", height)
        .attr("font-family", "Arial")
        .open();
    svg.tag("title").text(TITLE);
    svg.tag("desc").text(CAPTION);
    svg.tag("rect")
        .attr("width", 900)
        .attr("height", height)
        .attr("fill", "white")
        .empty();
    label(
        &mut svg,
        LEFT,
        32.0,
        "(a) Geological time and events",
        20,
        "start",
    );
    label(&mut svg, 112.0, 74.0, "ICS 2026/06", 13, "end");
    for unit in rows(data, "ics_intervals") {
        let older = number(unit, "/older/age_ma")?.min(old);
        let younger = number(unit, "/younger/age_ma")?.max(0.0);
        let width = x(younger) - x(older);
        if width <= 0.0 {
            continue;
        }
        let name = text(unit, "/name")?;
        let color = text(unit, "/color")?;
        svg.tag("rect")
            .attr("x", x(older))
            .attr("y", 54)
            .attr("width", width)
            .attr("height", 28)
            .attr("fill", color)
            .attr("fill-opacity", 0.73)
            .attr("stroke", "white")
            .open();
        svg.tag("title")
            .text(&format!("{name}, {older:.2}–{younger:.2} Ma"));
        svg.close();
        if width > 6.2 * name.chars().count() as f64 + 8.0 {
            label(&mut svg, x(older) + width / 2.0, 72.0, name, 11, "middle");
        }
    }
    for (index, (kind, title, color)) in [
        ("modeled event", "Model", ORANGE),
        ("mapped stratigraphic bound", "Mapped age", GREEN),
        ("measured apparent age", "Analytical", BLUE),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 105.0 + index as f64 * 22.0;
        label(&mut svg, 112.0, y + 4.0, title, 13, "end");
        line(&mut svg, (LEFT, y), (RIGHT, y), "#d5dce3", 0.8);
        for event in rows(data, "events").filter(|event| event["kind"] == kind) {
            let age = number(event, "/age_ma")?;
            let name = text(event, "/id")?;
            if let Some(error) = event["uncertainty_2sigma_ma"].as_f64() {
                line(
                    &mut svg,
                    (x((age + error).min(old)), y),
                    (x((age - error).max(0.0)), y),
                    color,
                    1.6,
                );
            }
            point(&mut svg, x(age), y, color, &format!("{name}, {age:.3} Ma"));
        }
    }
    for tick in 0..=5 {
        let age = old * f64::from(tick) / 5.0;
        let xx = x(age);
        line(&mut svg, (xx, 164.0), (xx, 171.0), "#445363", 1.0);
        label(&mut svg, xx, 188.0, &format!("{age:.1}"), 12, "middle");
    }
    label(
        &mut svg,
        (LEFT + RIGHT) / 2.0,
        210.0,
        "Age before present (Ma)",
        13,
        "middle",
    );
    let mut cursor = 234.0;
    if has_plate {
        label(
            &mut svg,
            LEFT,
            cursor + 12.0,
            "(b) EarthByte reconstructed latitude",
            18,
            "start",
        );
        let y = |lat: f64| cursor + 27.0 + (90.0 - lat) / 180.0 * 77.0;
        for lat in [-60.0, 0.0, 60.0] {
            line(&mut svg, (LEFT, y(lat)), (RIGHT, y(lat)), "#d5dce3", 0.8);
            label(
                &mut svg,
                112.0,
                y(lat) + 4.0,
                &format!("{lat:.0}°"),
                12,
                "end",
            );
        }
        let mut path = String::new();
        let mut start = true;
        for row in rows(plate, "points") {
            if let (Some(age), Some(lat)) = (
                row["input"]["age_ma"].as_f64(),
                row["reconstructed"]["latitude"].as_f64(),
            ) {
                write!(
                    path,
                    "{}{:.2},{:.2} ",
                    if start { "M" } else { "L" },
                    x(age),
                    y(lat)
                )?;
                start = false;
            } else {
                start = true;
            }
        }
        trace(&mut svg, &path, BLUE);
        let max = number(&data["paleolatitude"], "/maximum_requested_age_ma")?;
        label(
            &mut svg,
            LEFT,
            cursor + 122.0,
            &format!(
                "Present-day plate {} · available model sampled to {max:.1} Ma",
                data["paleolatitude"]["present_plate_id"]
            ),
            12,
            "start",
        );
        cursor += 142.0;
    }
    if !analytical.is_empty() {
        let header = if has_plate {
            "(c) Analytical ages"
        } else {
            "(b) Analytical ages"
        };
        label(&mut svg, LEFT, cursor + 12.0, header, 18, "start");
        let low = analytical
            .values()
            .flatten()
            .map(|row| row.1 - row.2.unwrap_or(0.0))
            .fold(f64::INFINITY, f64::min);
        let high = analytical
            .values()
            .flatten()
            .map(|row| row.1 + row.2.unwrap_or(0.0))
            .fold(f64::NEG_INFINITY, f64::max);
        let pad = ((high - low) * 0.12).max(0.01);
        let width = high - low + 2.0 * pad;
        let dx = |age| RIGHT - (age - low + pad) / width * (RIGHT - LEFT);
        let baseline = cursor + 99.0;
        line(
            &mut svg,
            (LEFT, baseline),
            (RIGHT, baseline),
            "#bdc7d0",
            1.0,
        );
        let densities: Vec<_> = analytical
            .iter()
            .map(|(&method, values)| {
                let count = values.len() as f64;
                let mean = values.iter().map(|row| row.1).sum::<f64>() / count;
                let sigma = (values.iter().map(|row| (row.1 - mean).powi(2)).sum::<f64>()
                    / (count - 1.0).max(1.0))
                .sqrt();
                let bandwidth = 1.06 * sigma * count.powf(-0.2);
                let density: Vec<_> = (0..=180)
                    .filter(|_| bandwidth > 0.0)
                    .map(|step| {
                        let age = low - pad + width * f64::from(step) / 180.0;
                        let sum: f64 = values
                            .iter()
                            .map(|row| (-0.5 * ((age - row.1) / bandwidth).powi(2)).exp())
                            .sum();
                        (
                            age,
                            sum / (count * bandwidth * std::f64::consts::TAU.sqrt()),
                        )
                    })
                    .collect();
                (method, bandwidth, density, values)
            })
            .collect();
        let top = densities
            .iter()
            .flat_map(|row| &row.2)
            .map(|row| row.1)
            .fold(0.0, f64::max);
        for (index, (method, bandwidth, density, values)) in densities.iter().take(5).enumerate() {
            let color = super::COLORS[index];
            if !density.is_empty() {
                let mut path = String::new();
                for (i, (age, value)) in density.iter().enumerate() {
                    write!(
                        path,
                        "{}{:.2},{:.2} ",
                        if i == 0 { "M" } else { "L" },
                        dx(*age),
                        baseline - value / top * 55.0
                    )?;
                }
                trace(&mut svg, &path, color);
            }
            let y = baseline + 8.0 + index as f64 * 7.0;
            for &(id, age, error) in *values {
                if let Some(error) = error {
                    line(
                        &mut svg,
                        (dx(age + error), y),
                        (dx(age - error), y),
                        color,
                        0.65,
                    );
                }
                point(
                    &mut svg,
                    dx(age),
                    y,
                    color,
                    &format!("{id}, {age:.3} Ma · {method}"),
                );
            }
            let name = method.rsplit(" · ").next().unwrap_or(method);
            let name: String = name.chars().take(23).collect();
            let left = LEFT + (index % 3) as f64 * 241.0;
            let legend_y = baseline + 80.0 + (index / 3) as f64 * 14.0;
            line(
                &mut svg,
                (left, legend_y - 3.0),
                (left + 14.0, legend_y - 3.0),
                color,
                1.8,
            );
            label(
                &mut svg,
                left + 20.0,
                legend_y,
                &format!("{name} · n {} · h {bandwidth:.1} Ma", values.len()),
                10,
                "start",
            );
        }
        for tick in 0..=5 {
            let age = low - pad + width * f64::from(tick) / 5.0;
            label(
                &mut svg,
                dx(age),
                baseline + 56.0,
                &format!("{age:.2}"),
                11,
                "middle",
            );
        }
        label(
            &mut svg,
            LEFT,
            baseline + 66.0,
            "Age (Ma) · 2σ bars where reported · h = kernel bandwidth",
            12,
            "start",
        );
    }
    svg.close();
    Ok(svg.finish())
}
