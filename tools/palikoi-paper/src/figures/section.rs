//! Publication figure from a replayed section. Core depths use the publisher's local datum.

use super::{label, line};
use crate::{Result, array, number, text};
use craft_svg::write::SvgWriter;
use serde_json::Value;
use std::fmt::Write as _;

pub(super) const TITLE: &str = "Geological section";
pub(super) const CAPTION: &str = "The profile uses the pinned terrain grid. Contact bars bracket changes between sampled survey units. Mapped fault crossings are surface picks. Dashed traces use the supplied apparent dip and maximum depth. When archived core runs are available, the lower panel shows up to six nearest projected holes on their reported local depths. Fill intensity represents whole-run recovery and short horizontal marks show published boundary picks.";

const LEFT: f64 = 105.0;
const RIGHT: f64 = 854.0;
const TOP: f64 = 102.0;
const BOTTOM: f64 = 280.0;
const TERRAIN: &str = "#0072b2";
const CONTACT: &str = "#996300";
const FAULT: &str = "#aa3377";
const PROJECTION: &str = "#d55e00";
const CORE: &str = "#00775e";

pub(super) fn available(evidence: &Value) -> bool {
    evidence["analysis"]["format"] == "crustal-cross-section-2d/v1"
        && evidence["analysis"]["result"]["surface"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["elevation_m"].as_f64().is_some()))
}

struct Projection {
    start: f64,
    end: f64,
    elevation: f64,
    depth: f64,
}

fn surface_at(samples: &[(f64, Option<f64>)], distance: f64) -> Option<f64> {
    match samples.binary_search_by(|sample| sample.0.total_cmp(&distance)) {
        Ok(index) => samples[index].1,
        Err(index) if index > 0 && index < samples.len() => {
            let (x0, y0) = samples[index - 1];
            let (x1, y1) = samples[index];
            let y0 = y0?;
            Some(y0 + (y1? - y0) * (distance - x0) / (x1 - x0))
        }
        _ => None,
    }
}

fn rows<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

pub(super) fn render(evidence: &Value) -> Result<String> {
    let result = &evidence["analysis"]["result"];
    let distance = number(result, "/total_length_m")?;
    if distance <= 0.0 {
        return Err("The section requires a positive transect length.".into());
    }
    let samples = array(result, "/surface")?
        .iter()
        .map(|row| Ok((number(row, "/distance_m")?, row["elevation_m"].as_f64())))
        .collect::<Result<Vec<_>>>()?;
    let offsets = rows(result, "structure_projections")
        .map(|row| -> Result<Option<Projection>> {
            let start = number(row, "/surface_distance_m")?;
            let Some(elevation) = surface_at(&samples, start) else {
                return Ok(None);
            };
            Ok(Some(Projection {
                start,
                end: number(row, "/bottom_distance_m")?,
                elevation,
                depth: number(row, "/depth_below_surface_m")?,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let offsets: Vec<_> = offsets.into_iter().flatten().collect();
    let (low, high) = samples
        .iter()
        .filter_map(|row| row.1)
        .chain(offsets.iter().map(|row| row.elevation - row.depth))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
            (lo.min(value), hi.max(value))
        });
    let pad = ((high - low) * 0.05).max(1.0);
    let bottom_elevation = low - pad;
    let elevation_span = high + pad - bottom_elevation;
    let x = |value: f64| LEFT + (RIGHT - LEFT) * value / distance;
    let y = |value: f64| BOTTOM - (BOTTOM - TOP) * (value - bottom_elevation) / elevation_span;
    let exaggeration = (BOTTOM - TOP) / elevation_span / ((RIGHT - LEFT) / distance);
    let mut holes: Vec<_> = rows(result, "borehole_sections")
        .flat_map(|layer| rows(layer, "columns"))
        .filter(|row| rows(row, "core_runs").next().is_some())
        .collect();
    holes.sort_by(|a, b| {
        let offset = |row: &Value| row["cross_track_m"].as_f64().unwrap_or(f64::INFINITY).abs();
        offset(a).total_cmp(&offset(b))
    });
    holes.truncate(6);
    holes.sort_by(|a, b| {
        let along = |row: &Value| row["distance_m"].as_f64().unwrap_or_default();
        along(a).total_cmp(&along(b))
    });
    let height = if holes.is_empty() { 341 } else { 632 };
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
    svg.tag("defs").open();
    svg.tag("clipPath").attr("id", "profile-extent").open();
    svg.tag("rect")
        .attr("x", LEFT)
        .attr("y", TOP)
        .attr("width", RIGHT - LEFT)
        .attr("height", BOTTOM - TOP)
        .empty();
    svg.close();
    svg.close();
    label(
        &mut svg,
        LEFT,
        31.0,
        "(a) Terrain and structures",
        23,
        "start",
    );
    label(
        &mut svg,
        RIGHT,
        31.0,
        &format!("VE = {exaggeration:.2}×"),
        15,
        "end",
    );
    label(
        &mut svg,
        LEFT,
        52.0,
        &format!("Elevation (m) · {}", text(result, "/vertical_datum")?),
        14,
        "start",
    );
    let has_contact = rows(result, "survey_sections").any(|track| {
        rows(track, "contacts_bracketed_by_sampling")
            .next()
            .is_some()
    });
    for (index, (name, color, _)) in [
        ("Terrain", TERRAIN, true),
        ("Contact bracket", CONTACT, has_contact),
        (
            "Mapped fault",
            FAULT,
            rows(result, "mapped_fault_crossings").next().is_some(),
        ),
        ("Specified dip", PROJECTION, !offsets.is_empty()),
    ]
    .into_iter()
    .filter(|entry| entry.2)
    .enumerate()
    {
        let key_x = LEFT + index as f64 * 174.0;
        line(&mut svg, (key_x, 75.0), (key_x + 20.0, 75.0), color, 3.0);
        label(&mut svg, key_x + 26.0, 79.0, name, 13, "start");
    }
    for tick in 0..=4 {
        let delta = f64::from(tick) / 4.0;
        let elevation = bottom_elevation + elevation_span * delta;
        let plot_y = y(elevation);
        line(&mut svg, (LEFT, plot_y), (RIGHT, plot_y), "#dbe2e7", 1.0);
        label(
            &mut svg,
            LEFT - 9.0,
            plot_y + 4.0,
            &format!("{elevation:.1}"),
            13,
            "end",
        );
        let plot_x = x(distance * delta);
        label(
            &mut svg,
            plot_x,
            BOTTOM + 19.0,
            &format!("{:.2}", distance * delta / 1000.0),
            13,
            "middle",
        );
    }
    svg.tag("g")
        .attr("clip-path", "url(#profile-extent)")
        .open();
    let mut profile = String::new();
    let mut stroke = 'M';
    for &(along, elevation) in &samples {
        if let Some(elevation) = elevation {
            write!(profile, "{stroke}{:.2} {:.2}", x(along), y(elevation))?;
            stroke = 'L';
        } else {
            stroke = 'M';
        }
    }
    svg.tag("path")
        .attr("d", profile)
        .attr("fill", "none")
        .attr("stroke", TERRAIN)
        .attr("stroke-width", 2.2)
        .empty();
    for track in rows(result, "survey_sections") {
        for row in rows(track, "contacts_bracketed_by_sampling") {
            let from = number(row, "/lower_distance_m")?;
            let to = number(row, "/upper_distance_m")?;
            if let Some(elevation) = surface_at(&samples, (from + to) * 0.5) {
                let marker = y(elevation) - 6.0;
                line(&mut svg, (x(from), marker), (x(to), marker), CONTACT, 3.5);
            }
        }
    }
    for row in rows(result, "mapped_fault_crossings") {
        let along = number(row, "/distance_m")?;
        if let Some(elevation) = surface_at(&samples, along) {
            svg.tag("circle")
                .attr("cx", x(along))
                .attr("cy", y(elevation))
                .attr("r", 4.5)
                .attr("fill", FAULT)
                .attr("stroke", "white")
                .empty();
        }
    }
    for row in offsets {
        svg.tag("line")
            .attr("x1", x(row.start))
            .attr("y1", y(row.elevation))
            .attr("x2", x(row.end))
            .attr("y2", y(row.elevation - row.depth))
            .attr("stroke", PROJECTION)
            .attr("stroke-width", 2.0)
            .attr("stroke-dasharray", "5 4")
            .empty();
    }
    svg.close();
    label(
        &mut svg,
        (LEFT + RIGHT) / 2.0,
        322.0,
        "Distance along transect (km)",
        14,
        "middle",
    );
    if !holes.is_empty() {
        core_panel(&mut svg, &holes)?;
    }
    svg.close();
    Ok(svg.finish())
}

fn core_panel(svg: &mut SvgWriter, holes: &[&Value]) -> Result<()> {
    let (top, bottom) = (402.0, 562.0);
    let depth = holes
        .iter()
        .flat_map(|hole| {
            rows(hole, "core_runs")
                .map(|row| &row["bottom_m"])
                .chain(rows(hole, "boundary_picks").map(|row| &row["plotted_depth_m"]))
        })
        .filter_map(Value::as_f64)
        .fold(1.0, f64::max);
    let y = |value: f64| top + (bottom - top) * value / depth;
    label(
        svg,
        LEFT,
        363.0,
        "(b) Projected core recovery and boundary picks",
        21,
        "start",
    );
    label(
        svg,
        RIGHT,
        387.0,
        "Recovery 0–100% by fill intensity",
        13,
        "end",
    );
    label(
        svg,
        LEFT,
        387.0,
        "Depth below local seafloor (m)",
        14,
        "start",
    );
    for tick in 0..=4 {
        let value = depth * f64::from(tick) / 4.0;
        let tick_y = y(value);
        line(svg, (LEFT, tick_y), (RIGHT, tick_y), "#dbe2e7", 1.0);
        label(
            svg,
            LEFT - 9.0,
            tick_y + 4.0,
            &format!("{value:.1}"),
            13,
            "end",
        );
    }
    for (index, hole) in holes.iter().enumerate() {
        let x = LEFT + (RIGHT - LEFT) * (index as f64 + 0.5) / holes.len() as f64;
        for row in rows(hole, "core_runs") {
            let top = y(number(row, "/top_m")?);
            let bottom = y(number(row, "/bottom_m")?);
            let recovery = number(row, "/recovery_pct")?;
            svg.tag("rect")
                .attr("x", x - 26.0)
                .attr("y", top)
                .attr("width", 52)
                .attr("height", (bottom - top).max(0.6))
                .attr("fill", CORE)
                .attr("fill-opacity", (recovery / 100.0).clamp(0.0, 1.0))
                .attr("stroke", "#4d6860")
                .attr("stroke-width", 0.2)
                .empty();
        }
        for row in rows(hole, "boundary_picks") {
            if let Some(value) = row["plotted_depth_m"].as_f64() {
                let y = y(value);
                line(svg, (x + 27.0, y), (x + 41.0, y), PROJECTION, 1.4);
            }
        }
        label(svg, x, 587.0, text(hole, "/borehole_id")?, 13, "middle");
        let along = number(hole, "/distance_m")? / 1000.0;
        label(svg, x, 606.0, &format!("{along:.2} km along"), 12, "middle");
    }
    Ok(())
}
