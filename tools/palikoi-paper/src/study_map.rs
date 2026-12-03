//! Vector publication figure from the study area's pinned survey geometry.

use super::{label, line};
use crate::{Result, array, number, text};
use craft_svg::write::SvgWriter;
use serde_json::Value;
use std::fmt::Write as _;

pub(super) const TITLE: &str = "Study-area geology";
const PALETTE: [&str; 8] = [
    "#f4ddac", "#b8ddf0", "#c2e3d9", "#ead2e2", "#f6e9ae", "#d9d1e4", "#c4dcf8", "#efcab6",
];

pub(super) fn available(evidence: &Value) -> bool {
    evidence["study_area"]["map"]["format"] == "palikoi-study-map/1"
}

pub(super) fn caption(evidence: &Value) -> Result<String> {
    let map = &evidence["study_area"]["map"];
    let mut caption = format!(
        "Local {} geometry at {}. The sample marks the site used by the calculation. Nearby observations are shown at their registered positions. The map uses a {}.",
        text(map, "/source_pack")?,
        text(map, "/source_scale")?,
        text(map, "/projection")?,
    );
    let omitted = map["omitted_shapes"].as_u64().unwrap_or_default();
    let points = map["omitted_points"].as_u64().unwrap_or_default();
    if omitted + points > 0 {
        let _ = write!(
            caption,
            " The figure budget omitted {omitted} shapes and {points} point records."
        );
    }
    Ok(caption)
}

pub(super) fn render(evidence: &Value) -> Result<String> {
    let map = &evidence["study_area"]["map"];
    let range = number(map, "/extent_radius_km")?;
    if !(0.1..=500.0).contains(&range) {
        return Err("Use a study map radius of 0.1–500 km.".into());
    }
    let sample = text(evidence, "/project/assay/record/attributes/assay/sample_id")?;
    let (left, top, size) = (75.0, 64.0, 440.0);
    let scale = size / (2.0 * range);
    let xy = |east: f64, north: f64| {
        (
            left + size / 2.0 + east * scale,
            top + size / 2.0 - north * scale,
        )
    };
    let locate = |position: &Value| -> Result<(f64, f64)> {
        Ok(xy(number(position, "/0")?, number(position, "/1")?))
    };
    let mut svg = SvgWriter::new();
    svg.tag("svg")
        .attr("xmlns", "http://www.w3.org/2000/svg")
        .attr("viewBox", "0 0 760 555")
        .attr("font-family", "Arial")
        .open();
    svg.tag("title").text(TITLE);
    svg.tag("defs").open();
    svg.tag("clipPath").attr("id", "area").open();
    svg.tag("rect")
        .attr("x", left)
        .attr("y", top)
        .attr("width", size)
        .attr("height", size)
        .empty();
    svg.close();
    svg.close();
    svg.tag("rect")
        .attr("width", 760)
        .attr("height", 555)
        .attr("fill", "#fff")
        .empty();
    label(&mut svg, left, 38.0, TITLE, 26, "start");
    svg.tag("g").attr("clip-path", "url(#area)").open();
    svg.tag("rect")
        .attr("x", left)
        .attr("y", top)
        .attr("width", size)
        .attr("height", size)
        .attr("fill", "#f1f4f5")
        .empty();
    let shapes = array(map, "/shapes")?;
    for item in shapes {
        let polygon = item["kind"] == "polygons";
        let mut path = String::new();
        for ring in array(item, "/parts")? {
            for (index, position) in array(ring, "")?.iter().enumerate() {
                let (x, y) = locate(position)?;
                write!(path, "{}{x:.2} {y:.2}", if index == 0 { 'M' } else { 'L' })?;
            }
            if polygon {
                path.push('Z');
            }
        }
        let index = item["feature_id"].as_u64().unwrap_or_default() as usize % PALETTE.len();
        svg.tag("path")
            .attr("d", path)
            .attr("fill-rule", "evenodd")
            .attr("fill", if polygon { PALETTE[index] } else { "none" })
            .attr("stroke", if polygon { "#6c7376" } else { "#374c58" })
            .attr("stroke-width", if polygon { 0.9 } else { 1.2 })
            .empty();
    }
    for point in array(map, "/context_points")? {
        let (x, y) = locate(&point["position_km"])?;
        svg.tag("circle")
            .attr("cx", x)
            .attr("cy", y)
            .attr("r", 2.6)
            .attr("fill", "#217296")
            .attr("opacity", 0.7)
            .empty();
    }
    let (x, y) = xy(0.0, 0.0);
    svg.tag("circle")
        .attr("cx", x)
        .attr("cy", y)
        .attr("r", 7.0)
        .attr("fill", "#b24b19")
        .attr("stroke", "#fff")
        .attr("stroke-width", 2.0)
        .empty();
    svg.close();
    svg.tag("rect")
        .attr("x", left)
        .attr("y", top)
        .attr("width", size)
        .attr("height", size)
        .attr("fill", "none")
        .attr("stroke", "#465c66")
        .empty();
    let y_base = top + size;
    for sign in [-1.0, 0.0, 1.0] {
        let (x, y) = xy(sign * range, sign * range);
        let mark = format!("{:.1}", sign * range);
        line(&mut svg, (x, y_base), (x, y_base + 6.0), "#465c66", 1.0);
        line(&mut svg, (left - 6.0, y), (left, y), "#465c66", 1.0);
        label(&mut svg, x, y_base + 22.0, &mark, 12, "middle");
        label(&mut svg, left - 10.0, y + 4.0, &mark, 12, "end");
    }
    label(
        &mut svg,
        left + size / 2.0,
        547.0,
        "East offset (km)",
        14,
        "middle",
    );
    svg.tag("g").attr("transform", "rotate(-90 22 284)").open();
    label(&mut svg, 22.0, 284.0, "North offset (km)", 14, "middle");
    svg.close();
    let key = 546.0;
    label(&mut svg, key, 87.0, "Map symbols", 15, "start");
    for (index, (mark, name, color)) in [
        ("●", "Modeled specimen", "#b24b19"),
        ("•", "Context record", "#217296"),
        ("■", "Survey polygons", "#b7a9c7"),
        ("━", "Mapped traces", "#374c58"),
    ]
    .into_iter()
    .enumerate()
    {
        if (index == 1 && array(map, "/context_points")?.is_empty())
            || (index == 2 && !shapes.iter().any(|shape| shape["kind"] == "polygons"))
            || (index == 3 && !shapes.iter().any(|shape| shape["kind"] == "lines"))
        {
            continue;
        }
        let y = 113.0 + 27.0 * index as f64;
        svg.tag("text")
            .attr("x", key)
            .attr("y", y)
            .attr("font-size", 17)
            .attr("fill", color)
            .text(mark);
        label(&mut svg, key + 25.0, y, name, 13, "start");
    }
    label(&mut svg, key, 243.0, sample, 16, "start");
    let site = &evidence["study_area"];
    label(
        &mut svg,
        key,
        265.0,
        &format!(
            "{:.4}°, {:.4}°",
            number(site, "/latitude")?,
            number(site, "/longitude")?
        ),
        13,
        "start",
    );
    svg.tag("path")
        .attr("d", "M575 327L582 305L589 327Z")
        .attr("fill", "#213345")
        .empty();
    label(&mut svg, 582.0, 298.0, "N", 13, "middle");
    let distance = 10_f64.powf((range / 2.0).log10().floor());
    let bar = distance * scale;
    line(&mut svg, (key, 380.0), (key + bar, 380.0), "#213345", 3.0);
    label(&mut svg, key, 401.0, &format!("{distance} km"), 13, "start");
    svg.close();
    Ok(svg.finish())
}
