mod domain;
mod history;
mod section;

use crate::{Bundle, Result, array, number, text};
use craft_svg::write::SvgWriter;
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[path = "study_map.rs"]
mod study_map;

const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 485.0;
const COLORS: [&str; 5] = ["#116686", "#B34926", "#367356", "#765591", "#7D5D18"];
const MARGIN: [f64; 4] = [102.0, 108.0, 864.0, 405.0];
const NAMES: [(&str, &str); 10] = [
    ("figure-1.svg", "figure-1.png"),
    ("figure-2.svg", "figure-2.png"),
    ("figure-3.svg", "figure-3.png"),
    ("figure-4.svg", "figure-4.png"),
    ("figure-5.svg", "figure-5.png"),
    ("figure-6.svg", "figure-6.png"),
    ("figure-7.svg", "figure-7.png"),
    ("figure-8.svg", "figure-8.png"),
    ("figure-9.svg", "figure-9.png"),
    ("figure-10.svg", "figure-10.png"),
];

pub(crate) struct Figure {
    pub(crate) title: String,
    pub(crate) caption: String,
    pub(crate) png: Vec<u8>,
    pub(crate) svg: String,
    pub(crate) file: &'static str,
}

impl Figure {
    pub(crate) fn pdf_file(&self) -> String {
        self.file.replace(".png", ".pdf")
    }

    pub(crate) fn point_size(&self, max_width: f32, max_height: f32) -> Result<(f32, f32)> {
        // PNG defines the image dimensions in its first chunk.
        let width = self.png.get(16..20).ok_or("Missing figure width.")?;
        let height = self.png.get(20..24).ok_or("Missing figure height.")?;
        let width = u32::from_be_bytes(width.try_into()?) as f32;
        let height = u32::from_be_bytes(height.try_into()?) as f32;
        if width == 0.0 || height == 0.0 {
            return Err("The figure has an empty image extent.".into());
        }
        let scale = (max_width / width).min(max_height / height);
        Ok((width * scale, height * scale))
    }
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
    if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
        let analysis = &evidence["analysis"];
        match analysis["format"].as_str() {
            Some("mantlume-coupled-transect-result/1") => return path_graphs(analysis, true),
            Some("mantlume-metapelite-path-result/1") => return path_graphs(analysis, false),
            Some("mantlume-trace-petrology-result/1") => {
                return Ok((vec![trace_graph(analysis)?], Vec::new()));
            }
            Some("mantlume-mars-cipw-result/1") => {
                return Ok((vec![norm_graph(analysis)?], Vec::new()));
            }
            Some(
                "palikoi-structural-fabric/1"
                | "palikoi-paleostress/1"
                | "palikoi-section-restoration/1"
                | "palikoi-stable-isotopes/1"
                | "palikoi-radiogenic-isotopes/1"
                | "palikoi-york-isochron/1"
                | "palikoi-cosmogenic-exposure/1"
                | "palikoi-seismic-catalog/1"
                | "palikoi-moment-tensor/1"
                | "palikoi-crustal-seismology/1"
                | "palikoi-potential-inversion/1"
                | "palikoi-thermal-inversion/1"
                | "palikoi-gnss-strain/1"
                | "palikoi-okada-slip-inversion/1"
                | "palikoi-groundwater-flow-2d/1"
                | "palikoi-reactive-transport-kinetic/1"
                | "palikoi-paleomag-demag/1"
                | "palikoi-paleomag-directions/1"
                | "palikoi-implicit-3d/1"
                | "palikoi-section-slice/1"
                | "palikoi-krige-3d/1",
            ) => return Ok((Vec::new(), Vec::new())),
            _ => {}
        }
        return Ok((analysis_graphs(evidence), Vec::new()));
    }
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

fn analysis_graphs(evidence: &Value) -> Vec<Graph> {
    let analysis = &evidence["analysis"];
    let result = &analysis["result"];
    let trace =
        |title, caption, axes: (&'static str, &'static str), rows: &Value, keys: (&str, &str)| {
            let mut graph = Graph::new(title, caption, axes.0, axes.1);
            let values: Vec<_> = rows
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| Some((row[keys.0].as_f64()?, row[keys.1].as_f64()?)))
                .collect();
            if !values.iter().any(Option::is_some) {
                return None;
            }
            graph.add("Reported calculation", values);
            Some(graph)
        };
    match analysis["format"].as_str() {
        Some("mantlume-metabasite-path-result/1") => trace("Modeled metabasite melt fraction",
            "Calculated melt volume fraction at the supplied pressure and temperature states. Gaps mark unresolved equilibrium boundaries.",
            ("Temperature (°C)", "Melt volume (%)"), &analysis["frames"], ("temperature_c", "melt_vol_percent")).into_iter().collect(),
        Some("geochronology-weighted-mean/v1") => {
            let Some(measurements) = analysis["request"]["measurements"].as_array() else { return Vec::new(); };
            let mut graph = Graph::new("Analytical ages",
                "Individual ages with their reported 2σ uncertainties. The horizontal reference gives the weighted age of the included pool.",
                "Measurement in source order", "Age (Ma)");
            let mut values = Vec::new();
            let mut errors = Vec::new();
            for (index, row) in measurements.iter().enumerate() {
                let x = (index + 1) as f64;
                if let Some(age) = row["age_ma"].as_f64() {
                    values.extend([Some((x, age)), None]);
                    if let Some(error) = row["uncertainty_2sigma_ma"].as_f64() {
                        errors.extend([Some((x, age - error)), Some((x, age + error)), None]);
                    }
                }
            }
            if values.is_empty() { return Vec::new(); }
            graph.add("Measured ages", values);
            graph.add("Analytical 2σ", errors);
            if let Some(mean) = result["statistics"]["mean_age_ma"].as_f64() {
                graph.add("Weighted mean", vec![Some((1.0, mean)), Some((measurements.len() as f64, mean))]);
            }
            vec![graph]
        }
        Some("geochronology-concordia/v1") => trace("U–Pb concordia",
            "The theoretical curve uses the isotope ratio convention in the saved result.",
            ("First isotope ratio", "Second isotope ratio"), &result["curve"], ("x", "y")).into_iter().collect(),
        Some("geochronology-luhf-evolution/v1") => trace("Time-corrected Lu–Hf",
            "Time-corrected epsilon values for the supplied dated spots and assumed reservoir constants.",
            ("Age (Ma)", "εHf(t)"), &result["spots"], ("age_ma", "epsilon_hf_t")).map(|mut graph| {
                let bars = result["spots"].as_array().into_iter().flatten().flat_map(|row| {
                    let Some((age,epsilon,error)) = row["age_ma"].as_f64().zip(row["epsilon_hf_t"].as_f64()).zip(row["epsilon_hf_t_2sigma"].as_f64()).map(|((a,e),u)|(a,e,u)) else { return [None;3] };
                    [Some((age,epsilon-error)),Some((age,epsilon+error)),None]
                }).collect::<Vec<_>>();
                if bars.iter().any(Option::is_some) { graph.add("Analytical 2σ", bars); }
                graph
            }).into_iter().collect(),
        Some("geochronology-kde-provenance/v1") => {
            let mut density = Graph::new("Detrital age distributions", "Adaptive Gaussian KDE of archived grain ages.", "Age (Ma)", "Density (per Ma)");
            let mut ordination = Graph::new("Age-provenance ordination", "Metric MDS of pairwise Wasserstein distances.", "First coordinate (Ma)", "Second coordinate (Ma)");
            let grid = result["grid_age_ma"].as_array();
            for sample in result["samples"].as_array().into_iter().flatten().take(COLORS.len()) {
                let id = sample["id"].as_str().unwrap_or("Sample");
                let values: Vec<_> = grid.into_iter().flatten().zip(sample["kde_per_ma"].as_array().into_iter().flatten())
                    .map(|(a,k)| a.as_f64().zip(k.as_f64())).collect();
                if !values.is_empty() { density.add(id,values); }
                if let Some(pair) = sample["mds_ma"][0].as_f64().zip(sample["mds_ma"][1].as_f64()) {
                    ordination.add(id,vec![Some(pair)]);
                }
            }
            [density,ordination].into_iter().filter(|graph| !graph.series.is_empty()).collect()
        }
        Some("palikoi-study-sensitivity-suite/1") => {
            let names = result["parameters_in_order"].as_array().into_iter().flatten();
            let indices = result["sensitivity"]["indices"].as_array().into_iter().flatten();
            let mut rows: Vec<_> = names.zip(indices).filter_map(|(name, row)| {
                Some((name.as_str()?,row["first_order"].as_f64()?,row["total_order"].as_f64()?))
            }).collect();
            rows.sort_by(|a,b| b.2.total_cmp(&a.2));
            if rows.is_empty() { return Vec::new(); }
            [("First-order Sobol effects",1),("Total-order Sobol effects",2)].into_iter().map(|(title,index)| {
                let mut graph = Graph::new(title,"Parameter sensitivity estimate on the archived range and seed.","Input parameter","Sobol index");
                graph.categories = rows.iter().map(|row| row.0.replace('_'," ")).collect();
                graph.add("Estimated effect", rows.iter().enumerate().map(|(i,row)| Some((i as f64, if index==1 { row.1 } else { row.2 }))).collect());
                graph
            }).collect()
        }
        Some("palikoi-modified-gaussian-spectrum/1") => [
            trace("Modified Gaussian fit","Calculated spectral reflectance in the measured wavelength domain.",
            ("Wavelength (µm)","Reflectance"),&result["spectrum"],("wavelength_um","fitted_reflectance")),
            trace("Spectral residual","Measured minus fitted log reflectance.",
            ("Wavelength (µm)","Log reflectance residual"),&result["spectrum"],("wavelength_um","residual_log_reflectance")),
        ].into_iter().flatten().collect(),
        Some("palikoi-basin-backstripping/1") => {
            let mut bounds = Graph::new("Paleowater sensitivity", "Subsidence uncertainty from the prescribed paleowater depth range.", "Age (Ma)", "Subsidence (m)");
            let frames = result["frames"].as_array();
            for (index, label) in ["Lower depth assumption", "Upper depth assumption"].into_iter().enumerate() {
                let points: Vec<_> = frames.into_iter().flatten().map(|row| row["age_ma"].as_f64().zip(row["paleowater_depth_bracket_m"][index].as_f64())).collect();
                if points.iter().any(Option::is_some) { bounds.add(label, points); }
            }
            [
                trace("Airy tectonic subsidence", "Backstripped tectonic subsidence relative to the prescribed sediment and water loads.",
                    ("Age (Ma)", "Subsidence (m)"), &result["frames"], ("age_ma", "airy_tectonic_subsidence_m")),
                (!bounds.series.is_empty()).then_some(bounds),
                trace("Basal thermal history", "Basal temperature along the backstripping history.",
                    ("Age (Ma)", "Temperature (°C)"), &result["frames"], ("age_ma", "basal_temperature_c")),
            ].into_iter().flatten().collect()
        }
        Some("talwani-polygon-gravity/v1") => trace("Gravitational response of the section",
            "Calculated downward-positive gravity from the supplied density contrasts and infinite-strike assumptions.",
            ("Along-section distance (m)", "Calculated gravity (mGal)"), &result["stations"], ("distance_m", "vertical_gravity_mgal")).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn embedded_figures(evidence: &Value) -> Result<Vec<(String, String, String)>> {
    if evidence["format"].as_str() != Some(crate::ANALYSIS_FORMAT) {
        if let Some(svg) = evidence
            .pointer("/consistency_audit/result/consistency_svg")
            .and_then(Value::as_str)
        {
            return Ok(vec![(
                "Cross-disciplinary physical consistency separation".into(),
                "Evaluated domain-pair z-score separation across verified agreements and quantitative tensions."
                    .into(),
                svg.into(),
            )]);
        }
        return Ok(Vec::new());
    }
    let analysis = &evidence["analysis"];
    let mut items: Vec<(String, String, String)> = Vec::new();
    let push_opt = |items: &mut Vec<(String, String, String)>, spec: Option<(&str, &str, &str)>| {
        if let Some((title, caption, svg)) = spec {
            items.push((title.into(), caption.into(), svg.into()));
        }
    };
    let primary: Option<(&str, &str, &str)> = match analysis["format"].as_str() {
        Some("palikoi-structural-fabric/1") => analysis
            .pointer("/result/stereonet_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Structural fabric stereonet",
                "Equal-area or equal-angle stereonet projection with Bingham eigenvectors, Fisher mean, and contour summary.",
                svg,
            )),
        Some("palikoi-paleostress/1") => analysis
            .pointer("/result/stress_evaluation/mohr_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "3D Mohr circle and fault slip tendency",
                "Reduced stress-tensor Mohr construction and resolved normal versus shear stress across evaluated fault planes.",
                svg,
            )),
        Some("palikoi-section-restoration/1") => analysis
            .pointer("/result/svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Balanced 2D cross-section restoration",
                "Deformed horizon geometry compared with pin-line restored bed lengths and Epard–Groshong detachment depth.",
                svg,
            )),
        Some("palikoi-stable-isotopes/1") => analysis
            .pointer("/result/svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Stable isotope fractionation and exchange",
                "Rayleigh vs. closed distillation, Taylor water-rock exchange trajectory, or clumped-isotope paleothermometry.",
                svg,
            )),
        Some("palikoi-radiogenic-isotopes/1") => analysis
            .pointer("/result/sr_nd_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Radiogenic Nd–Sr evolution and AFC mixing",
                "Decay-corrected initial epsilon Nd(t) vs. 87Sr/86Sr with binary mixing hyperbolas and DePaolo AFC paths.",
                svg,
            )),
        Some("palikoi-york-isochron/1") => analysis
            .pointer("/result/isochron_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "York (2004) correlated-error isochron",
                "Best-fit correlated-error isochron line, error ellipses, and confidence envelope.",
                svg,
            )),
        Some("palikoi-cosmogenic-exposure/1") => analysis
            .pointer("/result/banana_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Cosmogenic 26Al/10Be–10Be banana diagram",
                "Two-nuclide zero-erosion and steady-erosion boundaries plotted against SLHL-normalized sample compositions.",
                svg,
            )),
        Some("palikoi-seismic-catalog/1") => analysis
            .pointer("/result/fmd_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Gutenberg–Richter frequency–magnitude distribution",
                "Catalog completeness threshold Mc, Aki–Utsu b-value MLE fit, and cumulative event counts.",
                svg,
            )),
        Some("palikoi-moment-tensor/1") => analysis
            .pointer("/result/beachball_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Lower-hemisphere focal mechanism beachball",
                "Equal-area compressional quadrants, nodal planes, and principal T/P axes.",
                svg,
            )),
        Some("palikoi-crustal-seismology/1") => analysis
            .pointer("/result/hk_stack/hk_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Receiver-function H–kappa stacking surface",
                "Zhu–Kanamori Moho depth versus Vp/Vs ratio stack amplitude surface.",
                svg,
            )),
        Some("palikoi-potential-inversion/1") => analysis
            .pointer("/result/inversion_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Regularized 2D potential-field inversion",
                "Depth-weighted Tikhonov subsurface density or susceptibility section selected at the L-curve corner.",
                svg,
            )),
        Some("palikoi-thermal-inversion/1") => analysis
            .pointer("/result/thermal_inv_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Uniform vs. heterogeneous 2D heat-flow inversion",
                "Comparison of uniform basal-offset fit against unit-constrained k/A inversion on training and holdout stations.",
                svg,
            )),
        Some("palikoi-gnss-strain/1") => analysis
            .pointer("/result/strain_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "GNSS velocity field and principal strain-rate axes",
                "Horizontal GNSS site velocities paired with Delaunay and Shen principal extension/compression axes.",
                svg,
            )),
        Some("palikoi-okada-slip-inversion/1") => analysis
            .pointer("/result/slip_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Observed vs. Okada predicted surface displacements",
                "Bounded elastic half-space slip-inversion displacement fit across GNSS stations.",
                svg,
            )),
        Some("palikoi-groundwater-flow-2d/1") => analysis
            .pointer("/result/flow2d_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "2D hydraulic head contours and RK4 streamlines",
                "Finite-volume 2D confined or unconfined aquifer hydraulic head distribution, equipotential contours, wells, and particle capture zones.",
                svg,
            )),
        Some("palikoi-reactive-transport-kinetic/1") => analysis
            .pointer("/result/transport_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Kinetic reactive transport and cation exchange profiles",
                "Coupled 1D advection-dispersion with Transition-State-Theory mineral kinetics and Na-Ca-Mg cation exchange breakthrough.",
                svg,
            )),
        Some("palikoi-paleomag-demag/1") => analysis
            .pointer("/result/zijderveld_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Zijderveld orthogonal demagnetization and Kirschvink PCA",
                "Horizontal and vertical vector demagnetization projections with anchored and unanchored Principal Component Analysis trajectories.",
                svg,
            )),
        Some("palikoi-paleomag-directions/1") => analysis
            .pointer("/result/fold_test_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Tauxe bootstrap fold-test unfolding curve",
                "Principal orientation eigenvalue tau_1 across percent unfolding with nonparametric bootstrap confidence envelope.",
                svg,
            ))
            .or_else(|| {
                analysis.pointer("/result/paleolatitude_svg").and_then(Value::as_str).map(|svg| (
                    "APWP / EarthByte predicted paleolatitude curve",
                    "Expected APWP/EarthByte paleolatitude trajectory compared against site paleomagnetic inclination and uncertainty.",
                    svg,
                ))
            }),
        Some("palikoi-implicit-3d/1") => analysis
            .pointer("/result/model_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "3D implicit geological potential-field section",
                "Mid-Y cross-section of Hermite cokriged horizon isosurfaces and potential-field variance shading.",
                svg,
            )),
        Some("palikoi-section-slice/1") => analysis
            .pointer("/result/slice_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Oblique 2D cross-section slice from 3D implicit model",
                "Stratigraphic horizons and cokriging standard-deviation uncertainty extracted along the prescribed azimuth.",
                svg,
            )),
        Some("palikoi-krige-3d/1") => analysis
            .pointer("/result/krige3d_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "3D directional variography and kriged/simulated slice",
                "Experimental versus nested anisotropic model semivariograms paired with mid-Z spatial estimates.",
                svg,
            )),
        Some("palikoi-consistency-audit/1") => analysis
            .pointer("/result/consistency_svg")
            .and_then(Value::as_str)
            .map(|svg| (
                "Cross-disciplinary physical consistency separation",
                "Horizontal bar chart of evaluated domain-pair sigma separation showing verified agreements and open quantitative tensions.",
                svg,
            )),
        _ => None,
    };
    push_opt(&mut items, primary);
    if analysis["format"].as_str() == Some("palikoi-paleomag-directions/1")
        && analysis
            .pointer("/result/fold_test_svg")
            .and_then(Value::as_str)
            .is_some()
        && let Some(plat_svg) = analysis
            .pointer("/result/paleolatitude_svg")
            .and_then(Value::as_str)
    {
        items.push((
            "APWP / EarthByte predicted paleolatitude curve".into(),
            "Expected APWP/EarthByte paleolatitude trajectory compared against site paleomagnetic inclination and uncertainty."
                .into(),
            plat_svg.into(),
        ));
    }
    if analysis["format"].as_str() != Some("palikoi-consistency-audit/1")
        && let Some(audit_svg) = evidence
            .pointer("/consistency_audit/result/consistency_svg")
            .and_then(Value::as_str)
    {
        items.push((
            "Cross-disciplinary physical consistency separation".into(),
            "Evaluated domain-pair sigma separation showing verified agreements and quantitative tensions."
                .into(),
            audit_svg.into(),
        ));
    }
    if (2..=4).contains(&items.len()) {
        let composite = compose_panels_svg(&items)?;
        items.push((
            "Composite Round 3 multi-panel synthesis".into(),
            "Aligned publication composite of the diagnostic panels above in original units."
                .into(),
            composite,
        ));
    }
    Ok(items)
}

fn svg_inner_and_viewbox(svg: &str) -> Result<(String, &str)> {
    let (_, after_open) = svg
        .split_once("<svg")
        .ok_or("A composite panel has no <svg> root.")?;
    let (attrs, body) = after_open
        .split_once('>')
        .ok_or("A composite panel has an incomplete <svg> root.")?;
    let content = body
        .trim_end()
        .strip_suffix("</svg>")
        .ok_or("A composite panel has no </svg> end.")?;
    let viewbox = attrs
        .split("viewBox=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or("0 0 680 420")
        .to_owned();
    Ok((viewbox, content))
}

fn compose_panels_svg(panels: &[(String, String, String)]) -> Result<String> {
    let cols = 2usize;
    let panel_w = 450.0;
    let panel_h = 280.0;
    let rows = panels.len().div_ceil(cols);
    let height = (rows as f64) * panel_h;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 900 {height:.0}\" width=\"900\" height=\"{height:.0}\" font-family=\"Arial, sans-serif\"><rect width=\"900\" height=\"{height:.0}\" fill=\"#ffffff\"/>"
    );
    for (idx, (_, _, svg)) in panels.iter().enumerate() {
        let (viewbox, content) = svg_inner_and_viewbox(svg)?;
        let x = (idx % cols) as f64 * panel_w;
        let y = (idx / cols) as f64 * panel_h;
        let _ = write!(
            out,
            "<svg x=\"{x:.0}\" y=\"{y:.0}\" width=\"{panel_w:.0}\" height=\"{panel_h:.0}\" viewBox=\"{viewbox}\">{content}<text x=\"10\" y=\"22\" font-size=\"15\" font-weight=\"bold\" fill=\"#1f2328\">({})</text></svg>",
            char::from(b'a' + idx as u8)
        );
    }
    out.push_str("</svg>");
    Ok(out)
}

pub(crate) fn outline(evidence: &Value) -> Result<Vec<(String, String)>> {
    if section::available(evidence) {
        return Ok(vec![(section::TITLE.into(), section::CAPTION.into())]);
    }
    if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT)
        && let Some(figures) = evidence["figures"]
            .as_array()
            .filter(|figures| !figures.is_empty())
    {
        return figures
            .iter()
            .map(|figure| {
                Ok((
                    text(figure, "/title")?.into(),
                    text(figure, "/caption")?.into(),
                ))
            })
            .collect();
    }
    let embedded = embedded_figures(evidence)?;
    if !embedded.is_empty() && evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
        return Ok(embedded
            .into_iter()
            .map(|(title, caption, _)| (title, caption))
            .collect());
    }
    let mut items = charts(evidence)?
        .0
        .into_iter()
        .map(|chart| (chart.title, chart.caption))
        .collect::<Vec<_>>();
    for (title, caption, _) in embedded {
        items.push((title, caption));
    }
    if study_map::available(evidence) {
        items.push((study_map::TITLE.into(), study_map::caption(evidence)?));
    }
    if !history::data(evidence).is_null() {
        items.push((history::TITLE.into(), history::CAPTION.into()));
    }
    if let Some((title, caption)) = domain::description(evidence, &charts(evidence)?.0) {
        items.push((title.to_owned(), caption.to_owned()));
    }
    Ok(items)
}

fn rasterize_diagnostic(svg: &str, options: &usvg::Options) -> Result<Vec<u8>> {
    let tree = usvg::Tree::from_str(svg, options)?;
    let width = 1800;
    let scale = width as f32 / tree.size().width();
    let height = (scale * tree.size().height()).round() as u32;
    if height > 7200 {
        return Err("Choose up to 7200 pixels per diagnostic panel.".into());
    }
    let mut image =
        tiny_skia::Pixmap::new(width, height).ok_or("Unable to allocate diagnostic bitmap.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    publication_png(&image)
}

fn publication_png(image: &tiny_skia::Pixmap) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    craft_png::write_8bit(
        &mut png,
        image.width(),
        image.height(),
        craft_png::Layout::Rgba,
        image.data(),
    )?;
    // pHYs with 11,811 pixels per metre in x and y, unit metre, and the PNG CRC.
    const DPI_300: &[u8] = b"\x00\x00\x00\x09pHYs\x00\x00.\x23\x00\x00.\x23\x01\x78\xa5\x3f\x76";
    png.splice(33..33, DPI_300.iter().copied());
    Ok(png)
}

pub(crate) fn export(evidence: &Value, bundle: &mut Bundle) -> Result<Vec<Figure>> {
    let (charts, playback) = charts(evidence)?;
    let mut options = usvg::Options {
        font_family: "Arial".into(),
        ..Default::default()
    };
    options.fontdb_mut().load_system_fonts();
    let mut figures = Vec::new();
    if section::available(evidence) {
        let svg = section::render(evidence)?;
        let png = rasterize_diagnostic(&svg, &options)?;
        let (svg_name, png_name) = NAMES[0];
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        return Ok(vec![Figure {
            title: section::TITLE.into(),
            caption: section::CAPTION.into(),
            png,
            svg,
            file: png_name,
        }]);
    }
    if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT)
        && let Some(diagnostics) = evidence["figures"]
            .as_array()
            .filter(|figures| !figures.is_empty())
    {
        if diagnostics.len() > 5 {
            return Err("A diagnostic bundle supports at most five figures.".into());
        }
        for (record, (svg_name, png_name)) in diagnostics.iter().zip(NAMES) {
            let svg = text(record, "/svg")?;
            let png = rasterize_diagnostic(svg, &options)?;
            bundle.write(svg_name, svg.as_bytes())?;
            bundle.write(png_name, &png)?;
            figures.push(Figure {
                title: text(record, "/title")?.into(),
                caption: text(record, "/caption")?.into(),
                png,
                svg: svg.into(),
                file: png_name,
            });
        }
        return Ok(figures);
    }
    let embedded = embedded_figures(evidence)?;
    if !embedded.is_empty() && evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
        for ((title, caption, svg), (svg_name, png_name)) in embedded.into_iter().zip(NAMES) {
            let png = rasterize_diagnostic(&svg, &options)?;
            bundle.write(svg_name, svg.as_bytes())?;
            bundle.write(png_name, &png)?;
            figures.push(Figure {
                title,
                caption,
                png,
                svg,
                file: png_name,
            });
        }
        return Ok(figures);
    }
    for (graph, (svg_name, png_name)) in charts.iter().zip(NAMES) {
        let svg = scene(graph, None)?;
        let image = rasterize(&svg, 1800, &options)?;
        let png = publication_png(&image)?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title: graph.title.clone(),
            caption: graph.caption.clone(),
            png,
            svg,
            file: png_name,
        });
    }
    for (title, caption, svg) in embedded {
        let &(svg_name, png_name) = NAMES
            .get(figures.len())
            .ok_or("Missing embedded diagnostic figure slot.")?;
        let png = rasterize_diagnostic(&svg, &options)?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title,
            caption,
            png,
            svg,
            file: png_name,
        });
    }
    if study_map::available(evidence) {
        let &(svg_name, png_name) = NAMES.get(figures.len()).ok_or("Missing map figure slot.")?;
        let svg = study_map::render(evidence)?;
        let png = rasterize_diagnostic(&svg, &options)?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title: study_map::TITLE.into(),
            caption: study_map::caption(evidence)?,
            png,
            svg,
            file: png_name,
        });
    }
    if !history::data(evidence).is_null() {
        let &(svg_name, png_name) = NAMES
            .get(figures.len())
            .ok_or("Missing history figure slot.")?;
        let svg = history::render(evidence)?;
        let png = rasterize_diagnostic(&svg, &options)?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title: history::TITLE.into(),
            caption: history::CAPTION.into(),
            png,
            svg,
            file: png_name,
        });
    }
    if let Some((title, caption)) = domain::description(evidence, &charts) {
        let &(svg_name, png_name) = NAMES
            .get(figures.len())
            .ok_or("Missing domain figure slot.")?;
        let svg = domain::render(evidence, &charts)?;
        let png = rasterize_diagnostic(&svg, &options)?;
        bundle.write(svg_name, svg.as_bytes())?;
        bundle.write(png_name, &png)?;
        figures.push(Figure {
            title: title.into(),
            caption: caption.into(),
            svg,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_embedded_structural_stereonet_into_svg_and_png() {
        let evidence = serde_json::json!({
            "format": crate::ANALYSIS_FORMAT,
            "analysis": {
                "format": "palikoi-structural-fabric/1",
                "result": {
                    "stereonet_svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 420 420\" width=\"420\" height=\"420\"><rect width=\"420\" height=\"420\" fill=\"#ffffff\"/><circle cx=\"210\" cy=\"200\" r=\"165\" fill=\"none\" stroke=\"#2c3e50\" stroke-width=\"1.5\"/></svg>"
                }
            }
        });
        let dir =
            std::env::temp_dir().join(format!("palikoi-paper-figtest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut bundle = Bundle::new(dir.clone()).unwrap();
        let figs = export(&evidence, &mut bundle).unwrap();
        assert_eq!(figs.len(), 1);
        assert!(figs[0].svg.contains("<circle"));
        assert!(figs[0].png.starts_with(b"\x89PNG\r\n\x1a\n"));
        drop(bundle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_embedded_isotope_charts_into_svg_and_png() {
        let evidence = serde_json::json!({
            "format": crate::ANALYSIS_FORMAT,
            "analysis": {
                "format": "palikoi-york-isochron/1",
                "result": {
                    "isochron_svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 560 380\" width=\"560\" height=\"380\"><rect width=\"560\" height=\"380\" fill=\"#ffffff\"/><line x1=\"68\" y1=\"300\" x2=\"500\" y2=\"80\" stroke=\"#b34926\" stroke-width=\"2.0\"/></svg>"
                }
            }
        });
        let dir =
            std::env::temp_dir().join(format!("palikoi-paper-isofigtest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut bundle = Bundle::new(dir.clone()).unwrap();
        let figs = export(&evidence, &mut bundle).unwrap();
        assert_eq!(figs.len(), 1);
        assert!(figs[0].svg.contains("<line"));
        assert!(figs[0].png.starts_with(b"\x89PNG\r\n\x1a\n"));
        drop(bundle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_embedded_seismology_beachball_into_svg_and_png() {
        let evidence = serde_json::json!({
            "format": crate::ANALYSIS_FORMAT,
            "analysis": {
                "format": "palikoi-moment-tensor/1",
                "result": {
                    "beachball_svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 320 320\" width=\"320\" height=\"320\"><rect width=\"320\" height=\"320\" fill=\"#ffffff\"/><circle cx=\"160\" cy=\"160\" r=\"132\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"2.0\"/></svg>"
                }
            }
        });
        let dir =
            std::env::temp_dir().join(format!("palikoi-paper-seismotest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut bundle = Bundle::new(dir.clone()).unwrap();
        let figs = export(&evidence, &mut bundle).unwrap();
        assert_eq!(figs.len(), 1);
        assert!(figs[0].svg.contains("<circle"));
        assert!(figs[0].png.starts_with(b"\x89PNG\r\n\x1a\n"));
        drop(bundle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_embedded_hydro_and_paleomag_svgs_into_svg_and_png() {
        for (fmt, key, svg) in [
            (
                "palikoi-groundwater-flow-2d/1",
                "flow2d_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 680 460\" width=\"680\" height=\"460\"><rect width=\"680\" height=\"460\" fill=\"#ffffff\"/><line x1=\"64\" y1=\"44\" x2=\"544\" y2=\"400\" stroke=\"#116686\" stroke-width=\"2\"/></svg>",
            ),
            (
                "palikoi-paleomag-demag/1",
                "zijderveld_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 520 480\" width=\"520\" height=\"480\"><rect width=\"520\" height=\"480\" fill=\"#ffffff\"/><circle cx=\"260\" cy=\"240\" r=\"4\" fill=\"#116686\"/></svg>",
            ),
            (
                "palikoi-paleomag-directions/1",
                "fold_test_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 600 380\" width=\"600\" height=\"380\"><rect width=\"600\" height=\"380\" fill=\"#ffffff\"/><polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"2.5\" points=\"68,300 300,90 540,260\"/></svg>",
            ),
        ] {
            let evidence = serde_json::json!({
                "format": crate::ANALYSIS_FORMAT,
                "analysis": {
                    "format": fmt,
                    "result": {
                        key: svg
                    }
                }
            });
            let dir = std::env::temp_dir().join(format!(
                "palikoi-paper-hydropaleo-{}-{}",
                key,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let mut bundle = Bundle::new(dir.clone()).unwrap();
            let figs = export(&evidence, &mut bundle).unwrap();
            assert_eq!(figs.len(), 1);
            assert!(figs[0].png.starts_with(b"\x89PNG\r\n\x1a\n"));
            drop(bundle);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn renders_embedded_implicit3d_and_krige3d_svgs_into_svg_and_png() {
        for (fmt, key, svg) in [
            (
                "palikoi-implicit-3d/1",
                "model_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 660 420\" width=\"660\" height=\"420\"><rect width=\"660\" height=\"420\" fill=\"#ffffff\"/><polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"2.4\" points=\"68,120 350,210 620,300\"/></svg>",
            ),
            (
                "palikoi-section-slice/1",
                "slice_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 660 420\" width=\"660\" height=\"420\"><rect width=\"660\" height=\"420\" fill=\"#ffffff\"/><polyline fill=\"none\" stroke=\"#B34926\" stroke-width=\"2.4\" points=\"68,200 350,150 620,220\"/></svg>",
            ),
            (
                "palikoi-krige-3d/1",
                "krige3d_svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 680 360\" width=\"680\" height=\"360\"><rect width=\"680\" height=\"360\" fill=\"#ffffff\"/><circle cx=\"180\" cy=\"180\" r=\"4\" fill=\"#116686\"/></svg>",
            ),
        ] {
            let evidence = serde_json::json!({
                "format": crate::ANALYSIS_FORMAT,
                "analysis": {
                    "format": fmt,
                    "result": {
                        key: svg
                    }
                }
            });
            let dir = std::env::temp_dir().join(format!(
                "palikoi-paper-imp3d-{}-{}",
                key,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let mut bundle = Bundle::new(dir.clone()).unwrap();
            let figs = export(&evidence, &mut bundle).unwrap();
            assert_eq!(figs.len(), 1);
            assert!(figs[0].png.starts_with(b"\x89PNG\r\n\x1a\n"));
            drop(bundle);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn renders_consistency_and_multipanel_composite_figures_into_svg_and_png() {
        let svg_a = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 600 380\" width=\"600\" height=\"380\"><rect width=\"600\" height=\"380\" fill=\"#ffffff\"/><polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"2.5\" points=\"68,300 300,90 540,260\"/></svg>";
        let svg_b = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 600 380\" width=\"600\" height=\"380\"><rect width=\"600\" height=\"380\" fill=\"#ffffff\"/><line x1=\"68\" y1=\"280\" x2=\"540\" y2=\"110\" stroke=\"#b34926\" stroke-width=\"2.5\"/></svg>";
        let evidence = serde_json::json!({
            "format": crate::ANALYSIS_FORMAT,
            "analysis": {
                "format": "palikoi-paleomag-directions/1",
                "result": {
                    "fold_test_svg": svg_a,
                    "paleolatitude_svg": svg_b
                }
            },
            "consistency_audit": {
                "format": "palikoi-consistency-audit/1",
                "result": {
                    "consistency_svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 200\" width=\"720\" height=\"200\"><rect width=\"720\" height=\"200\" fill=\"#ffffff\"/><rect x=\"240\" y=\"62\" width=\"120\" height=\"20\" fill=\"#b34926\"/></svg>"
                }
            }
        });
        let dir =
            std::env::temp_dir().join(format!("palikoi-paper-composite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut bundle = Bundle::new(dir.clone()).unwrap();
        let figs = export(&evidence, &mut bundle).unwrap();
        // fold test + APWP + consistency + composite synthesis = 4 figures
        assert_eq!(figs.len(), 4);
        assert!(figs[3].title.contains("Composite"));
        assert!(figs[3].svg.contains("(a)"));
        assert!(figs[3].svg.contains("(c)"));
        assert!(figs[3].png.starts_with(b"\x89PNG\r\n\x1a\n"));
        drop(bundle);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
