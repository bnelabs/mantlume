use crate::{Bundle, Result, array, number, text};
use craft_svg::write::SvgWriter;
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;

const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 485.0;
const COLORS: [&str; 5] = ["#116686", "#B34926", "#367356", "#765591", "#7D5D18"];
const MARGIN: [f64; 4] = [102.0, 108.0, 864.0, 405.0];

pub(crate) struct Figure {
    pub(crate) title: String,
    pub(crate) caption: String,
    pub(crate) png: Vec<u8>,
    pub(crate) file: &'static str,
}

struct Series {
    name: String,
    points: Vec<Option<(f64, f64)>>,
}

struct Graph {
    title: String,
    caption: String,
    x_name: &'static str,
    y_name: &'static str,
    categories: Vec<String>,
    series: Vec<Series>,
}

impl Graph {
    fn new(title: &str, caption: &str, x_name: &'static str, y_name: &'static str) -> Self {
        Self {
            title: title.into(),
            caption: caption.into(),
            x_name,
            y_name,
            categories: Vec::new(),
            series: Vec::new(),
        }
    }

    fn add(&mut self, name: impl Into<String>, points: Vec<Option<(f64, f64)>>) {
        self.series.push(Series {
            name: name.into(),
            points,
        });
    }
}

fn points(frames: &[Value], x: &str, y: &str) -> Result<Vec<Option<(f64, f64)>>> {
    frames
        .iter()
        .map(|row| Ok(Some((number(row, x)?, number(row, y)?))))
        .collect()
}

fn path_graphs(result: &Value, coupled: bool) -> Result<(Vec<Graph>, Vec<String>)> {
    let frames = array(result, "/frames")?;
    let mut path = Graph::new(
        "Pressure and temperature path",
        "Calculated pressure and temperature at each saved equilibrium step. The path follows the input order.",
        "Temperature (°C)",
        "Pressure (GPa)",
    );
    path.add(
        "Calculated state",
        points(frames, "/temperature_c", "/pressure_gpa")?,
    );
    let age_labels = frames
        .iter()
        .enumerate()
        .map(|(i, frame)| {
            let step = format!("Step {} of {}", i + 1, frames.len());
            match frame["elapsed_myr"].as_f64() {
                Some(t) => format!("{step}  |  {t:.2} Myr elapsed"),
                None => step,
            }
        })
        .collect();

    let mut dominant = BTreeMap::<String, f64>::new();
    let all_phases = frames
        .iter()
        .map(|frame| array(frame, "/phases"))
        .collect::<Result<Vec<_>>>()?;
    for phase in all_phases.iter().flat_map(|phases| phases.iter()) {
        let name = text(phase, "/code")?;
        let weight = number(phase, "/wt_percent")?;
        dominant
            .entry(name.to_owned())
            .and_modify(|high| *high = high.max(weight))
            .or_insert(weight);
    }
    let mut dominant = dominant.into_iter().collect::<Vec<_>>();
    dominant.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let x = |i, frame: &Value| -> Result<f64> {
        if coupled {
            number(frame, "/elapsed_myr")
        } else {
            Ok(i as f64 + 1.0)
        }
    };
    let axis = if coupled {
        "Elapsed time (Myr)"
    } else {
        "Saved step"
    };
    let mut abundance = Graph::new(
        "Modeled phase abundance",
        "Up to four phases with the highest peak weight fractions. Weights use the modeled wet bulk before extraction. The complete phase populations are in the replay.",
        axis,
        "Phase weight (wt%)",
    );
    for (code, _) in dominant.iter().take(4) {
        let amounts = all_phases
            .iter()
            .zip(frames)
            .enumerate()
            .map(|(i, (phases, frame))| {
                let weight = phases
                    .iter()
                    .find(|phase| phase["code"].as_str() == Some(code))
                    .map(|phase| number(phase, "/wt_percent"))
                    .transpose()?
                    .unwrap_or(0.);
                Ok(Some((x(i, frame)?, weight)))
            })
            .collect::<Result<_>>()?;
        abundance.add(code, amounts);
    }
    let mut graphs = vec![path];
    if !abundance.series.is_empty() {
        graphs.push(abundance);
    }
    if coupled {
        let mut export = Graph::new(
            "Cumulative phase extraction",
            "Simulated cumulative fluid and melt removed after each equilibrium, expressed per kg of initial modeled bulk. The input escape rates describe scenario assumptions.",
            axis,
            "Extracted mass (kg/kg initial)",
        );
        export.add(
            "Fluid",
            points(
                frames,
                "/elapsed_myr",
                "/inventory_after_extraction/total_extracted_fluid_kg",
            )?,
        );
        export.add(
            "Melt",
            points(
                frames,
                "/elapsed_myr",
                "/inventory_after_extraction/total_extracted_melt_kg",
            )?,
        );
        graphs.push(export);
    }
    Ok((graphs, age_labels))
}

fn trace_graph(result: &Value) -> Result<Graph> {
    let case = array(result, "/cases")?
        .first()
        .ok_or("Missing partitioning case.")?;
    let caption = format!(
        "Measured input concentrations and calculated melt for the first saved case ({}). The project retains all partitioning cases and coefficient sensitivities.",
        text(case, "/process")?,
    );
    let mut graph = Graph::new(
        "Trace element concentrations",
        &caption,
        "Element",
        "Concentration (ppm)",
    );
    let elements = array(case, "/elements")?;
    graph.categories = elements
        .iter()
        .map(|element| text(element, "/element").map(str::to_owned))
        .collect::<Result<_>>()?;
    for (name, path) in [
        ("Input assay", "/initial_ppm"),
        ("Calculated melt", "/melt_ppm"),
    ] {
        graph.add(
            name,
            elements
                .iter()
                .enumerate()
                .map(|(index, element)| Ok(Some((index as f64, number(element, path)?))))
                .collect::<Result<_>>()?,
        );
    }
    Ok(graph)
}

fn norm_graph(result: &Value) -> Result<Graph> {
    let frames = array(result, "/frames")?;
    let mut graph = Graph::new(
        "Normative mineral sensitivity",
        "Calculated normative mineral weights at each prescribed ferric-iron fraction. The APXS measurement is the oxide assay associated with this project.",
        "Ferric Fe / total Fe",
        "Normative abundance (wt%)",
    );
    for (name, path) in [
        ("Plagioclase", "/plagioclase_wt_percent"),
        ("Clinopyroxene", "/norm_wt_percent/clinopyroxene"),
        ("Olivine", "/norm_wt_percent/olivine"),
        ("Hypersthene", "/norm_wt_percent/hypersthene"),
    ] {
        graph.add(name, points(frames, "/ferric_iron_fraction", path)?);
    }
    Ok(graph)
}

fn assay_graph(evidence: &Value) -> Result<Graph> {
    let base = "/project/assay/record/attributes/assay/measurements";
    let measured = evidence
        .pointer(base)
        .ok_or("Missing assay measurements.")?;
    let unit = match text(measured, "/units")? {
        "wt_percent" => "Concentration (wt%)",
        "ppm" => "Concentration (ppm)",
        units => return Err(format!("Unsupported assay units {units}.").into()),
    };
    let values = measured["values"]
        .as_object()
        .ok_or("Missing measured assay values.")?;
    if values.is_empty() {
        return Err("Measured assay values are empty.".into());
    }
    let mut graph = Graph::new(
        "Measured sample composition",
        "Published analytical values from the assay record. The project retains the analytical method, original units, exclusions and reported uncertainty.",
        "Analyte",
        unit,
    );
    graph.categories = values.keys().cloned().collect();
    let samples = values
        .values()
        .enumerate()
        .map(|(i, value)| {
            let n = value.as_f64().ok_or("Expected a numeric assay entry.")?;
            Ok(Some((i as f64, n)))
        })
        .collect::<Result<_>>()?;
    graph.add("Source assay", samples);
    Ok(graph)
}

struct View {
    lo: f64,
    hi: f64,
    step: f64,
}

impl View {
    fn fit(values: impl Iterator<Item = f64>) -> Result<Self> {
        let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
            (lo.min(value), hi.max(value))
        });
        if !lo.is_finite() || !hi.is_finite() {
            return Err("A chart needs at least one finite value.".into());
        }
        let pad = if lo == hi {
            (lo.abs() * 0.08).max(0.005)
        } else {
            (hi - lo) * 0.035
        };
        let a = if lo >= 0.0 {
            (lo - pad).max(0.0)
        } else {
            lo - pad
        };
        let b = hi + pad;
        let factor = 10_f64.powf(((b - a) / 5.).log10().floor());
        let step = [1., 2., 2.5, 5., 10.]
            .into_iter()
            .find(|s| *s * factor >= (b - a) / 5.)
            .unwrap_or(10.)
            * factor;
        Ok(Self {
            lo: (a / step).floor() * step,
            hi: (b / step).ceil() * step,
            step,
        })
    }

    fn fraction(&self, value: f64) -> f64 {
        (value - self.lo) / (self.hi - self.lo)
    }

    fn ticks(&self) -> impl Iterator<Item = f64> + '_ {
        let count = ((self.hi - self.lo) / self.step).round() as usize;
        (0..=count.min(20)).map(|i| self.lo + i as f64 * self.step)
    }

    fn tick_label(&self, value: f64) -> String {
        let precision = (1.0 - self.step.log10().floor()).clamp(0., 8.) as usize;
        let text = format!("{value:.precision$}");
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    }
}

fn label(svg: &mut SvgWriter, x: f64, y: f64, value: &str, size: u32, anchor: &str) {
    svg.tag("text")
        .attr("x", x)
        .attr("y", y)
        .attr("font-size", size)
        .attr("fill", "#213345")
        .attr("text-anchor", anchor)
        .text(value);
}

fn line(svg: &mut SvgWriter, a: (f64, f64), b: (f64, f64), color: &str, width: f64) {
    svg.tag("line")
        .attr("x1", a.0)
        .attr("y1", a.1)
        .attr("x2", b.0)
        .attr("y2", b.1)
        .attr("stroke", color)
        .attr("stroke-width", width)
        .empty();
}

fn scene(graph: &Graph, marker: Option<(usize, &str)>) -> Result<String> {
    let values = || {
        graph
            .series
            .iter()
            .flat_map(|s| s.points.iter().flatten().copied())
    };
    let mut x_axis = View::fit(values().map(|(x, _)| x))?;
    if !graph.categories.is_empty() {
        x_axis.lo = -0.55;
        x_axis.hi = graph.categories.len() as f64 - 0.45;
    }
    let y_axis = View::fit(values().map(|(_, y)| y))?;
    let [left, top, right, bottom] = MARGIN;
    let x = |value| left + (right - left) * x_axis.fraction(value);
    let y = |value| bottom - (bottom - top) * y_axis.fraction(value);
    let mut svg = SvgWriter::new();
    svg.root()
        .attr("viewBox", "0 0 900 485")
        .attr("width", 900)
        .attr("height", 485)
        .attr("font-family", "Arial, Helvetica, sans-serif")
        .open();
    svg.tag("title").text(&graph.title);
    svg.tag("desc").text(&graph.caption);
    svg.tag("rect")
        .attr("width", WIDTH)
        .attr("height", HEIGHT)
        .attr("fill", "white")
        .empty();
    label(&mut svg, left, 37., &graph.title, 26, "start");
    if let Some((_, caption)) = marker {
        label(&mut svg, right, 37., caption, 17, "end");
    }
    for (i, series) in graph.series.iter().enumerate() {
        let color = COLORS[i % COLORS.len()];
        let start = left + i as f64 * 180.;
        line(&mut svg, (start, 72.), (start + 22., 72.), color, 3.);
        label(&mut svg, start + 29., 77., &series.name, 15, "start");
    }
    for value in y_axis.ticks() {
        let py = y(value);
        line(&mut svg, (left, py), (right, py), "#D9E2E9", 1.);
        label(
            &mut svg,
            left - 12.,
            py + 4.,
            &y_axis.tick_label(value),
            15,
            "end",
        );
    }
    line(&mut svg, (left, top), (left, bottom), "#506275", 1.4);
    line(&mut svg, (left, bottom), (right, bottom), "#506275", 1.4);
    if graph.categories.is_empty() {
        for value in x_axis.ticks() {
            let px = x(value);
            line(&mut svg, (px, bottom), (px, bottom + 5.), "#506275", 1.);
            label(
                &mut svg,
                px,
                bottom + 23.,
                &x_axis.tick_label(value),
                15,
                "middle",
            );
        }
    } else {
        let size = if graph.categories.len() > 23 { 11 } else { 14 };
        for (i, name) in graph.categories.iter().enumerate() {
            label(&mut svg, x(i as f64), bottom + 22., name, size, "middle");
        }
    }
    label(
        &mut svg,
        (left + right) * 0.5,
        461.,
        graph.x_name,
        17,
        "middle",
    );
    svg.tag("g")
        .attr("transform", "translate(29 257) rotate(-90)")
        .open();
    label(&mut svg, 0., 0., graph.y_name, 17, "middle");
    svg.close();
    for (i, series) in graph.series.iter().enumerate() {
        let color = COLORS[i % COLORS.len()];
        if graph.categories.is_empty() {
            let mut path = String::new();
            let mut previous = false;
            for entry in &series.points {
                if let Some((a, b)) = entry {
                    let command = if previous { 'L' } else { 'M' };
                    let _ = write!(path, "{command}{:.3},{:.3} ", x(*a), y(*b));
                }
                previous = entry.is_some();
            }
            svg.tag("path")
                .attr("d", path.trim_end())
                .attr("fill", "none")
                .attr("stroke", color)
                .attr("stroke-width", 2.8)
                .attr("stroke-linejoin", "round")
                .open();
            svg.close();
        }
        let offset = if graph.categories.is_empty() {
            0.0
        } else {
            i as f64 * 10. - (graph.series.len() - 1) as f64 * 5.
        };
        for &(a, b) in series.points.iter().flatten() {
            svg.tag("circle")
                .attr("cx", x(a) + offset)
                .attr("cy", y(b))
                .attr("r", 3.2)
                .attr("fill", color)
                .empty();
        }
    }
    if let Some((step, _)) = marker
        && let Some(Some((a, b))) = graph
            .series
            .first()
            .and_then(|series| series.points.get(step))
    {
        svg.tag("circle")
            .attr("cx", x(*a))
            .attr("cy", y(*b))
            .attr("r", 8)
            .attr("fill", "#172838")
            .attr("stroke", "white")
            .attr("stroke-width", 3.0)
            .empty();
    }
    svg.close();
    Ok(svg.finish())
}

fn rasterize(svg: &str, width: u32, options: &usvg::Options) -> Result<tiny_skia::Pixmap> {
    let height = (f64::from(width) * HEIGHT / WIDTH).round() as u32;
    let mut image =
        tiny_skia::Pixmap::new(width, height).ok_or("Unable to allocate chart bitmap.")?;
    let tree = usvg::Tree::from_str(svg, options)?;
    let scale = width as f32 / WIDTH as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    Ok(image)
}

fn charts(evidence: &Value) -> Result<(Vec<Graph>, Vec<String>)> {
    let result = &evidence["project"]["simulation"];
    let format = text(result, "/format")?;
    let (mut charts, playback) = match format {
        "mantlume-coupled-transect-result/1" => path_graphs(result, true)?,
        "mantlume-metapelite-path-result/1" => path_graphs(result, false)?,
        "mantlume-trace-petrology-result/1" => (vec![trace_graph(result)?], Vec::new()),
        "mantlume-mars-cipw-result/1" => (vec![norm_graph(result)?], Vec::new()),
        _ => return Err(format!("This version cannot chart {format}.").into()),
    };
    charts.push(assay_graph(evidence)?);
    Ok((charts, playback))
}

pub(crate) fn outline(evidence: &Value) -> Result<Vec<(String, String)>> {
    Ok(charts(evidence)?
        .0
        .into_iter()
        .map(|chart| (chart.title, chart.caption))
        .collect())
}

pub(crate) fn export(evidence: &Value, bundle: &mut Bundle) -> Result<Vec<Figure>> {
    let (charts, playback) = charts(evidence)?;
    let mut options = usvg::Options {
        font_family: "Arial".into(),
        ..Default::default()
    };
    options.fontdb_mut().load_system_fonts();
    let mut figures = Vec::new();
    for (graph, (svg_name, png_name)) in charts.iter().zip([
        ("figure-1.svg", "figure-1.png"),
        ("figure-2.svg", "figure-2.png"),
        ("figure-3.svg", "figure-3.png"),
        ("figure-4.svg", "figure-4.png"),
    ]) {
        let svg = scene(graph, None)?;
        let image = rasterize(&svg, 1800, &options)?;
        let mut png = Vec::new();
        craft_png::write_8bit(
            &mut png,
            image.width(),
            image.height(),
            craft_png::Layout::Rgba,
            image.data(),
        )?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title: graph.title.clone(),
            caption: graph.caption.clone(),
            png,
            file: png_name,
        });
    }
    if playback.len() > 1 {
        let chart = &charts[0];
        let last = playback.len() - 1;
        let frames = playback.len().min(32);
        let options_gif = craft_gif::write::Options {
            speed: 15,
            ..Default::default()
        };
        let mut writer = None;
        for frame in 0..frames {
            let index = frame * last / (frames - 1);
            let svg = scene(chart, Some((index, &playback[index])))?;
            let image = rasterize(&svg, 630, &options)?;
            if writer.is_none() {
                writer = Some(craft_gif::write::AnimationWriter::new(
                    Vec::new(),
                    image.width(),
                    image.height(),
                    options_gif,
                )?);
            }
            let prepared = craft_gif::write::prepare_frame(
                image.width(),
                image.height(),
                image.take(),
                options_gif.speed,
            )?;
            writer
                .as_mut()
                .unwrap()
                .write_prepared_frame(prepared, if frame + 1 == frames { 75 } else { 15 })?;
        }
        bundle.write("pressure-temperature.gif", &writer.unwrap().finish()?)?;
    }
    Ok(figures)
}
