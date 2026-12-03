//! Multi-panel publication figures using replayed calculation series.

use super::{Graph, label, line, scene};
use crate::Result;
use craft_svg::write::SvgWriter;
use serde_json::Value;
use std::fmt::Write;

const DIAGNOSTICS: &str = "Aligned scientific results";
const DIAGNOSTIC_CAPTION: &str = "Panels reproduce the recorded series and preserve each quantity's original units and model or observation basis.";
const POSTERIOR: &str = "Posterior parameter distributions";
const POSTERIOR_CAPTION: &str = "Histograms and joint scatter show evenly spaced post-burn-in draws. The inversion receipt retains diagnostics from the full ensemble.";

fn posterior(evidence: &Value) -> Option<&Value> {
    let draw = evidence.pointer("/analysis/result/plot_draws")?;
    evidence["analysis"]["format"]
        .as_str()
        .filter(|format| *format == "palikoi-study-inversion/1")?;
    Some(draw)
}

fn can_group(evidence: &Value, graphs: &[Graph]) -> bool {
    let result = evidence
        .pointer("/analysis/format")
        .or_else(|| evidence.pointer("/project/simulation/format"));
    graphs.len() >= 2
        && matches!(
            result.and_then(Value::as_str),
            Some(
                "palikoi-basin-backstripping/1"
                    | "mantlume-coupled-transect-result/1"
                    | "geochronology-kde-provenance/v1"
                    | "palikoi-study-sensitivity-suite/1"
                    | "palikoi-modified-gaussian-spectrum/1"
            )
        )
}

pub(super) fn description(
    evidence: &Value,
    graphs: &[Graph],
) -> Option<(&'static str, &'static str)> {
    if posterior(evidence).is_some() {
        Some((POSTERIOR, POSTERIOR_CAPTION))
    } else if can_group(evidence, graphs) {
        Some((DIAGNOSTICS, DIAGNOSTIC_CAPTION))
    } else {
        None
    }
}

pub(super) fn render(evidence: &Value, graphs: &[Graph]) -> Result<String> {
    if let Some(data) = posterior(evidence) {
        return corner(data);
    }
    let columns = if graphs.len() == 2 { 1 } else { 2 };
    let panel_width = if columns == 1 { 900 } else { 450 };
    let panel_height = if columns == 1 { 485 } else { 243 };
    let height = panel_height * graphs.len().min(4).div_ceil(columns);
    let mut output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 900 {height}\" width=\"900\" height=\"{height}\"><title>{DIAGNOSTICS}</title><rect width=\"900\" height=\"{height}\" fill=\"white\"/>"
    );
    for (index, graph) in graphs.iter().take(4).enumerate() {
        let rendered = scene(graph, None)?;
        let (_, content) = rendered
            .split_once("<svg")
            .ok_or("A domain panel has no SVG root.")?;
        let (_, content) = content
            .split_once('>')
            .ok_or("A domain panel has an incomplete SVG root.")?;
        let content = content
            .trim_end()
            .strip_suffix("</svg>")
            .ok_or("A domain panel has no SVG end.")?;
        write!(
            output,
            "<svg x=\"{}\" y=\"{}\" width=\"{panel_width}\" height=\"{panel_height}\" viewBox=\"0 0 900 485\" font-family=\"Arial\">{content}<text x=\"22\" y=\"38\" font-size=\"19\">({})</text></svg>",
            index % columns * panel_width,
            index / columns * panel_height,
            char::from(b'a' + index as u8)
        )?;
    }
    output.push_str("</svg>");
    Ok(output)
}

fn corner(data: &Value) -> Result<String> {
    let names = data["parameters_in_order"]
        .as_array()
        .ok_or("The posterior has no parameter order.")?;
    let draws = data["values"]
        .as_array()
        .filter(|values| values.len() >= 2)
        .ok_or("The posterior figure needs at least two draws.")?;
    let n = names.len().min(6);
    if n == 0 {
        return Err("The posterior figure needs at least one parameter.".into());
    }
    let columns: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            draws
                .iter()
                .map(|draw| {
                    draw[i]
                        .as_f64()
                        .ok_or("A posterior draw is missing a numeric parameter.")
                })
                .collect::<std::result::Result<_, _>>()
        })
        .collect::<std::result::Result<_, _>>()?;
    let bounds: Vec<_> = columns
        .iter()
        .map(|values| {
            let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lo, hi)
        })
        .collect();
    let side = (740.0 / n as f64).min(264.0);
    let height = 156.0 + side * n as f64;
    let mut svg = SvgWriter::new();
    svg.root()
        .attr("viewBox", format!("0 0 900 {height}"))
        .attr("width", 900)
        .attr("height", height)
        .attr("font-family", "Arial")
        .open();
    svg.tag("title").text(POSTERIOR);
    svg.tag("desc").text(POSTERIOR_CAPTION);
    svg.tag("rect")
        .attr("width", 900)
        .attr("height", height)
        .attr("fill", "white")
        .empty();
    label(&mut svg, 104.0, 30.0, POSTERIOR, 21, "start");
    label(
        &mut svg,
        104.0,
        54.0,
        &format!(
            "{} archived draws · {} of {} parameters",
            draws.len(),
            n,
            names.len()
        ),
        12,
        "start",
    );
    let coordinate = |index: usize, value: f64| {
        let (lo, hi) = bounds[index];
        if hi > lo {
            (value - lo) / (hi - lo)
        } else {
            0.5
        }
    };
    for row in 0..n {
        for col in 0..=row {
            let left = 104.0 + col as f64 * side;
            let base = 76.0 + (row + 1) as f64 * side - 20.0;
            let scale = side - 32.0;
            if row == col {
                let mut bins = [0; 16];
                for &value in &columns[row] {
                    bins[((coordinate(row, value) * 16.0) as usize).min(15)] += 1;
                }
                let max = f64::from(bins.iter().copied().max().unwrap_or(1));
                let width = scale / 16.0;
                for (i, count) in bins.into_iter().enumerate() {
                    let h = f64::from(count) / max * scale * 0.88;
                    svg.tag("rect")
                        .attr("x", left + i as f64 * width)
                        .attr("y", base - h)
                        .attr("width", width - 0.5)
                        .attr("height", h)
                        .attr("fill", "#0072b2")
                        .empty();
                }
            } else {
                for (&x, &y) in columns[col].iter().zip(&columns[row]) {
                    svg.tag("circle")
                        .attr("cx", left + coordinate(col, x) * scale)
                        .attr("cy", base - coordinate(row, y) * scale)
                        .attr("r", 1.3)
                        .attr("fill", "#00578e")
                        .attr("fill-opacity", 0.27)
                        .empty();
                }
            }
            line(
                &mut svg,
                (left, base),
                (left + scale, base),
                "#607181",
                0.85,
            );
            line(
                &mut svg,
                (left, base),
                (left, base - scale),
                "#607181",
                0.85,
            );
            let (lo, hi) = bounds[col];
            label(&mut svg, left, base + 12.0, &format!("{lo:.3}"), 9, "start");
            label(
                &mut svg,
                left + scale,
                base + 12.0,
                &format!("{hi:.3}"),
                9,
                "end",
            );
            if row + 1 == n {
                let name: String = names[col]
                    .as_str()
                    .unwrap_or("Parameter")
                    .replace('_', " ")
                    .chars()
                    .take(22)
                    .collect();
                label(
                    &mut svg,
                    left + scale / 2.0,
                    base + 30.0,
                    &name,
                    9.0_f64 as u32,
                    "middle",
                );
            }
            if col == 0 && row > 0 {
                let name: String = names[row]
                    .as_str()
                    .unwrap_or("Parameter")
                    .replace('_', " ")
                    .chars()
                    .take(15)
                    .collect();
                label(&mut svg, left - 9.0, base - scale * 0.52, &name, 9, "end");
            }
        }
    }
    svg.close();
    Ok(svg.finish())
}
