use crate::{experiment::field, json::Value, project::study::rows};

#[derive(Clone)]
pub(super) struct Sample {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) error: Option<f64>,
    pub(super) id: String,
}

pub(super) struct Series {
    pub(super) title: String,
    pub(super) samples: Vec<Sample>,
    pub(super) connected: bool,
}

pub(super) struct Chart {
    pub(super) title: String,
    pub(super) x: &'static str,
    pub(super) y: &'static str,
    pub(super) linked: &'static str,
    pub(super) series: Vec<Series>,
    pub(super) horizontal_bars: bool,
    pub(super) age_bands: Vec<(f64, f64, String, u32)>,
}

impl Chart {
    pub(super) fn new(title: &str, x: &'static str, y: &'static str, linked: &'static str) -> Self {
        Self {
            title: title.into(),
            x,
            y,
            linked,
            series: Vec::new(),
            horizontal_bars: false,
            age_bands: Vec::new(),
        }
    }

    pub(super) fn samples(&self) -> impl Iterator<Item = &Sample> {
        self.series.iter().flat_map(|series| &series.samples)
    }

    pub(super) fn push(&mut self, name: &str, samples: Vec<Sample>, connected: bool) {
        if !samples.is_empty() {
            self.series.push(Series {
                title: name.into(),
                samples,
                connected,
            });
        }
    }

    fn line(&mut self, name: &str, values: &[Value], x: &str, y: &str, error: &str) {
        self.push(
            name,
            values
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    Some(Sample {
                        x: row.get(x)?.number()?,
                        y: row.get(y)?.number()?,
                        error: row.get(error).and_then(Value::number),
                        id: row
                            .get("id")
                            .or_else(|| row.get("sample_id"))
                            .and_then(Value::text)
                            .map_or_else(|| format!("Record {}", index + 1), str::to_owned),
                    })
                })
                .collect(),
            true,
        );
    }
}

fn age_bands(result: &Value) -> Vec<(f64, f64, String, u32)> {
    rows(result, "timescale_intervals")
        .iter()
        .filter_map(|unit| {
            let name = unit.get("name")?.text()?;
            let color =
                u32::from_str_radix(unit.get("color")?.text()?.trim_start_matches('#'), 16).ok()?;
            Some((
                unit.get("younger")?.get("age_ma")?.number()?,
                unit.get("older")?.get("age_ma")?.number()?,
                name.into(),
                color,
            ))
        })
        .collect()
}

const DISTANCE: &str = "Distance along section (m)";
const AGE: &str = "Age (Ma)";

pub(in crate::native) fn supports(format: &str) -> bool {
    matches!(
        format,
        crate::cross_section::SECTION
            | crate::cross_section::ASSEMBLY
            | crate::cross_section::GRAVITY
            | crate::cross_section::THERMAL
            | crate::geochronology::COMPARE
            | crate::geochronology::LUHF
            | crate::geochronology::CONCORDIA
            | crate::uq::SOBOL
            | crate::uq::INVERSION
            | "palikoi-hypothesis-comparison/1"
            | crate::stratigraphy::backstrip::FORMAT
            | crate::isotopes::STABLE_FORMAT
            | crate::isotopes::RADIOGENIC_FORMAT
            | crate::isotopes::ISOCHRON_FORMAT
            | crate::isotopes::COSMOGENIC_FORMAT
            | crate::seismology::CATALOG_FORMAT
            | crate::seismology::MOMENT_TENSOR_FORMAT
            | crate::seismology::CRUSTAL_FORMAT
            | crate::geophysics_inv::POTENTIAL_INV_FORMAT
            | crate::geophysics_inv::THERMAL_INV_FORMAT
            | crate::tectonics::geodesy::STRAIN_FORMAT
            | crate::tectonics::geodesy::SLIP_INV_FORMAT
            | crate::aqueous::flow2d::FORMAT
            | crate::aqueous::transport::KINETIC_FORMAT
            | crate::paleomag::DEMAG_FORMAT
            | crate::paleomag::DIRECTION_FORMAT
            | crate::implicit3d::MODEL_FORMAT
            | crate::implicit3d::SLICE_FORMAT
            | crate::spatial_stats::krige3d::FORMAT
    )
}

fn section(result: &Value, charts: &mut Vec<Chart>) {
    let mut terrain = Chart::new(
        "Terrain and interpreted units",
        DISTANCE,
        "Elevation (m)",
        "distance",
    );
    terrain.line(
        "Terrain",
        rows(result, "surface"),
        "distance_m",
        "elevation_m",
        "",
    );
    if let Some(interpretation) = result.get("interpreted_lithology") {
        for unit in rows(interpretation, "units") {
            let name = unit
                .get("lithology")
                .and_then(Value::text)
                .unwrap_or("Interpreted unit");
            let mut points: Vec<_> = rows(unit, "vertices")
                .iter()
                .filter_map(|row| {
                    let Value::Array(pair) = row else {
                        return None;
                    };
                    let [x, y] = pair.as_slice() else {
                        return None;
                    };
                    Some(Sample {
                        x: x.number()?,
                        y: -y.number()?,
                        error: None,
                        id: name.into(),
                    })
                })
                .collect();
            if let Some(first) = points.first().cloned() {
                points.push(first);
            }
            terrain.push(name, points, true);
        }
    }
    for source in rows(result, "borehole_sections") {
        let mut holes = Vec::new();
        for hole in rows(source, "columns") {
            let Some(x) = hole.get("distance_m").and_then(Value::number) else {
                continue;
            };
            let id = hole
                .get("borehole_id")
                .and_then(Value::text)
                .unwrap_or("Borehole");
            if let Some(surface) = terrain.series.first().and_then(|series| {
                series
                    .samples
                    .iter()
                    .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            }) {
                holes.push(Sample {
                    x,
                    y: surface.y,
                    error: None,
                    id: id.into(),
                });
            }
        }
        terrain.push("Borehole projected to terrain", holes, false);
    }
    charts.push(terrain);
}

fn gravity(result: &Value, charts: &mut Vec<Chart>) {
    let mut chart = Chart::new(
        "Talwani gravity",
        DISTANCE,
        "Vertical gravity (mGal)",
        "distance",
    );
    let values = rows(result, "stations");
    chart.line(
        "Calculated",
        values,
        "distance_m",
        "vertical_gravity_mgal",
        "",
    );
    chart.push(
        "Observed",
        values
            .iter()
            .filter_map(|row| {
                Some(Sample {
                    x: row.get("distance_m")?.number()?,
                    y: row.get("vertical_gravity_mgal")?.number()?
                        + row.get("observed_minus_modeled_mgal")?.number()?,
                    error: None,
                    id: row.get("id")?.text()?.into(),
                })
            })
            .collect(),
        false,
    );
    charts.push(chart);
}

fn thermal(result: &Value, charts: &mut Vec<Chart>) {
    let top = result
        .get("grid_top_depth_below_section_datum_m")
        .and_then(Value::number)
        .unwrap_or(0.0);
    let mut chart = Chart::new(
        "Section isotherms and reaction projections",
        DISTANCE,
        "Depth below datum (m)",
        "distance",
    );
    for contour in rows(result, "isotherms") {
        let Some(temp) = contour.get("temperature_c").and_then(Value::number) else {
            continue;
        };
        chart.push(
            &format!("{temp} °C"),
            rows(contour, "column_crossings")
                .iter()
                .filter_map(|row| {
                    Some(Sample {
                        x: row.get("distance_m")?.number()?,
                        y: top + row.get("depth_m")?.number()?,
                        error: None,
                        id: format!("{temp} °C"),
                    })
                })
                .collect(),
            false,
        );
    }
    for contour in rows(result, "projected_isograds") {
        let name = contour
            .get("criterion")
            .and_then(|row| row.get("id"))
            .and_then(Value::text)
            .unwrap_or("Reaction projection");
        chart.line(
            name,
            rows(contour, "column_crossings"),
            "distance_m",
            "depth_below_section_datum_m",
            "",
        );
        if let Some(series) = chart.series.last_mut() {
            series.connected = false;
        }
    }
    charts.push(chart);
    let mut chart = Chart::new(
        "Conductive surface heat flow",
        DISTANCE,
        "Heat flow (mW/m²)",
        "distance",
    );
    let dx = result.get("dx_m").and_then(Value::number).unwrap_or(1.0);
    chart.push(
        "First grid face",
        rows(result, "first_face_upward_heat_flow_w_m2")
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                Some(Sample {
                    x: i as f64 * dx,
                    y: v.number()? * 1000.0,
                    error: None,
                    id: format!("Column {}", i + 1),
                })
            })
            .collect(),
        true,
    );
    charts.push(chart);
}

pub(super) fn from_receipt(receipt: &Value) -> Result<Vec<Chart>, String> {
    let format = field(receipt, "format")?
        .text()
        .ok_or("Missing chart evidence format.")?;
    let result = receipt.get("result").unwrap_or(receipt);
    let mut charts = Vec::new();
    match format {
        crate::cross_section::SECTION => section(result, &mut charts),
        crate::cross_section::ASSEMBLY => {
            section(field(result, "section")?, &mut charts);
            if let Some(value) = result.get("gravity") {
                gravity(value, &mut charts);
            }
            if let Some(value) = result.get("thermal") {
                thermal(value, &mut charts);
            }
        }
        crate::cross_section::GRAVITY => gravity(result, &mut charts),
        crate::cross_section::THERMAL => thermal(result, &mut charts),
        crate::geochronology::CONCORDIA => {
            let mut chart = Chart::new(
                "U–Pb concordia",
                "First isotope ratio",
                "Second isotope ratio",
                "isotope-ratio",
            );
            chart.line("Concordia", rows(result, "curve"), "x", "y", "");
            charts.push(chart);
        }
        crate::geochronology::LUHF => {
            let mut chart = Chart::new(
                "Time-corrected Lu–Hf",
                AGE,
                "εHf(t) · 2σ where reported",
                "age",
            );
            chart.line(
                "Dated spots",
                rows(result, "spots"),
                "age_ma",
                "epsilon_hf_t",
                "epsilon_hf_t_2sigma",
            );
            chart.age_bands = age_bands(result);
            if let Some(series) = chart.series.last_mut() {
                series.connected = false;
            }
            charts.push(chart);
        }
        crate::geochronology::COMPARE => {
            let mut chart = Chart::new(
                "Analytical age density",
                AGE,
                "Kernel density (per Ma)",
                "age",
            );
            let ages = rows(result, "grid_age_ma");
            chart.age_bands = age_bands(result);
            for series in rows(result, "samples") {
                let id = series
                    .get("id")
                    .and_then(Value::text)
                    .unwrap_or("Dated sample");
                chart.push(
                    id,
                    ages.iter()
                        .zip(rows(series, "kde_per_ma"))
                        .filter_map(|(x, y)| {
                            Some(Sample {
                                x: x.number()?,
                                y: y.number()?,
                                error: None,
                                id: id.into(),
                            })
                        })
                        .collect(),
                    true,
                );
            }
            charts.push(chart);
        }
        crate::uq::SOBOL => {
            let mut chart = Chart::new(
                "Sobol sensitivity",
                "Sobol index",
                "Parameter in source order",
                "parameters",
            );
            chart.horizontal_bars = true;
            let sensitivity = field(result, "sensitivity")?;
            for (name, key) in [
                ("First order", "first_order"),
                ("Total order", "total_order"),
            ] {
                chart.push(
                    name,
                    rows(sensitivity, "indices")
                        .iter()
                        .zip(rows(result, "parameters_in_order"))
                        .enumerate()
                        .filter_map(|(i, (row, parameter))| {
                            Some(Sample {
                                x: row.get(key)?.number()?,
                                y: (i + 1) as f64 + if key == "first_order" { -0.13 } else { 0.13 },
                                error: None,
                                id: parameter.text()?.into(),
                            })
                        })
                        .collect(),
                    false,
                );
            }
            charts.push(chart);
        }
        crate::uq::INVERSION => {
            for (index, parameter) in rows(field(result, "sampler")?, "parameters")
                .iter()
                .enumerate()
            {
                let name = parameter
                    .get("parameter")
                    .and_then(Value::text)
                    .unwrap_or("Parameter");
                let mut chart = Chart::new(
                    name,
                    "Posterior percentile (%)",
                    "Parameter value",
                    "posterior-quantile",
                );
                chart.push(
                    "Posterior quantiles",
                    [5., 16., 50., 84., 95.]
                        .into_iter()
                        .zip(rows(parameter, "quantiles_05_16_50_84_95"))
                        .filter_map(|(x, v)| {
                            Some(Sample {
                                x,
                                y: v.number()?,
                                error: None,
                                id: format!("{x}% quantile"),
                            })
                        })
                        .collect(),
                    true,
                );
                charts.push(chart);
                if let Some(draws) = result.get("plot_draws") {
                    let samples: Vec<_> = rows(draws, "values")
                        .iter()
                        .filter_map(|row| {
                            let Value::Array(values) = row else {
                                return None;
                            };
                            values.get(index)?.number()
                        })
                        .collect();
                    if let Some(&first) = samples.first() {
                        let (low, high) = samples
                            .iter()
                            .fold((first, first), |(a, b), &x| (a.min(x), b.max(x)));
                        let width = ((high - low) / 16.).max(low.abs().max(1e-12) * 1e-9);
                        let mut bins = [0; 16];
                        for value in samples {
                            bins[(((value - low) / width) as usize).min(15)] += 1;
                        }
                        let mut histogram = Chart::new(
                            &format!("{name} · posterior histogram"),
                            "Parameter value",
                            "Archived draw count",
                            "posterior-histogram",
                        );
                        histogram.push(
                            "Saved posterior plot draws",
                            bins.into_iter()
                                .enumerate()
                                .flat_map(|(i, count)| {
                                    let left = low + i as f64 * width;
                                    [left, left + width].map(|x| Sample {
                                        x,
                                        y: f64::from(count),
                                        error: None,
                                        id: format!("Bin {}", i + 1),
                                    })
                                })
                                .collect(),
                            true,
                        );
                        charts.push(histogram);
                    }
                }
            }
        }
        "palikoi-hypothesis-comparison/1" => {
            let mut chart = Chart::new(
                "Held-out hypothesis comparison",
                "Hypothesis in source order",
                "Fit WAIC",
                "hypotheses",
            );
            let states = rows(receipt, "hypotheses");
            chart.push(
                "Fit WAIC",
                states
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| {
                        Some(Sample {
                            x: (i + 1) as f64,
                            y: row
                                .get("bayesian")?
                                .get("inference")?
                                .get("fit_waic")?
                                .number()?,
                            error: None,
                            id: row.get("id")?.text()?.into(),
                        })
                    })
                    .collect(),
                false,
            );
            charts.push(chart);
            for (title, unit, key) in [
                ("Reserved phase presence", "F1 score", "phase_presence_f1"),
                (
                    "Reserved mineral modes",
                    "Mode RMSE (wt% points)",
                    "phase_mode_rmse_wt_percent",
                ),
            ] {
                let mut chart = Chart::new(title, "Hypothesis in source order", unit, "hypotheses");
                chart.push(
                    title,
                    states
                        .iter()
                        .enumerate()
                        .filter_map(|(i, row)| {
                            Some(Sample {
                                x: (i + 1) as f64,
                                y: row.get("metrics")?.get(key)?.number()?,
                                error: None,
                                id: row.get("id")?.text()?.into(),
                            })
                        })
                        .collect(),
                    false,
                );
                charts.push(chart);
            }
        }
        crate::stratigraphy::backstrip::FORMAT => {
            let mut chart = Chart::new(
                "Backstripped subsidence",
                AGE,
                "Airy tectonic subsidence (m)",
                "age",
            );
            chart.line(
                "Airy",
                rows(result, "frames"),
                "age_ma",
                "airy_tectonic_subsidence_m",
                "",
            );
            chart.line(
                "Flexural",
                rows(result, "frames"),
                "age_ma",
                "flexural_tectonic_subsidence_m",
                "",
            );
            charts.push(chart);
        }
        crate::isotopes::STABLE_FORMAT => {
            if let Some(wr) = result.get("water_rock") {
                let mut chart = Chart::new(
                    "Taylor (1977) water-rock exchange",
                    "W/R mass ratio",
                    "Rock delta (permil)",
                    "water-rock",
                );
                chart.line(
                    "Closed system",
                    rows(wr, "points"),
                    "wr_ratio",
                    "closed_rock_delta_permil",
                    "",
                );
                chart.line(
                    "Open system",
                    rows(wr, "points"),
                    "wr_ratio",
                    "open_rock_delta_permil",
                    "",
                );
                charts.push(chart);
            }
            if let Some(ray) = result.get("rayleigh") {
                let mut chart = Chart::new(
                    "Rayleigh distillation vs. closed equilibrium",
                    "Remaining fraction f",
                    "delta (permil)",
                    "rayleigh",
                );
                chart.line(
                    "Rayleigh residual",
                    rows(ray, "points"),
                    "f_remaining",
                    "residual_delta_permil",
                    "",
                );
                chart.line(
                    "Closed residual",
                    rows(ray, "points"),
                    "f_remaining",
                    "closed_residual_delta_permil",
                    "",
                );
                charts.push(chart);
            }
            if !rows(result, "clumped").is_empty() {
                let mut chart = Chart::new(
                    "Clumped isotope paleothermometry",
                    "Temperature (C)",
                    "Delta47 (permil)",
                    "clumped",
                );
                chart.line(
                    "Samples",
                    rows(result, "clumped"),
                    "temperature_c",
                    "delta47_permil",
                    "",
                );
                charts.push(chart);
            }
        }
        crate::isotopes::RADIOGENIC_FORMAT => {
            let mut chart = Chart::new(
                "Epsilon Nd(t) vs. Initial 87Sr/86Sr",
                "Initial 87Sr/86Sr",
                "Epsilon Nd(t)",
                "sr-nd",
            );
            chart.push(
                "Samples",
                rows(result, "samples")
                    .iter()
                    .filter_map(|row| {
                        Some(Sample {
                            x: row.get("initial_sr87_sr86")?.number()?,
                            y: row.get("epsilon_nd_t")?.number()?,
                            error: None,
                            id: row.get("id")?.text()?.into(),
                        })
                    })
                    .collect(),
                false,
            );
            if let Some(mix) = result.get("mixing") {
                chart.line(
                    "Binary mixing",
                    rows(mix, "points"),
                    "sr87_sr86",
                    "epsilon_nd",
                    "",
                );
            }
            if let Some(afc) = result.get("afc") {
                chart.line(
                    "DePaolo AFC",
                    rows(afc, "points"),
                    "sr87_sr86",
                    "epsilon_nd",
                    "",
                );
            }
            charts.push(chart);
        }
        crate::isotopes::ISOCHRON_FORMAT => {
            let mut chart = Chart::new(
                "York (2004) isochron",
                "Parent/Reference",
                "Daughter/Reference",
                "isochron",
            );
            chart.line(
                "Best-fit line",
                rows(result, "fit_line"),
                "x",
                "y",
                "y_1sigma",
            );
            chart.push(
                "Measurements",
                rows(result, "points")
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| {
                        Some(Sample {
                            x: row.get("x")?.number()?,
                            y: row.get("y")?.number()?,
                            error: row.get("y_1sigma").and_then(Value::number),
                            id: row
                                .get("id")
                                .and_then(Value::text)
                                .map_or_else(|| format!("P{}", i + 1), str::to_owned),
                        })
                    })
                    .collect(),
                false,
            );
            charts.push(chart);
        }
        crate::isotopes::COSMOGENIC_FORMAT => {
            let mut chart = Chart::new(
                "Cosmogenic 26Al/10Be banana diagram",
                "SLHL-normalized 10Be (atoms/g)",
                "Normalized 26Al/10Be",
                "cosmogenic",
            );
            chart.line(
                "Zero erosion",
                rows(result, "zero_erosion_curve"),
                "be10_atoms_g",
                "al26_be10_ratio",
                "",
            );
            chart.line(
                "Steady erosion",
                rows(result, "steady_erosion_curve"),
                "be10_atoms_g",
                "al26_be10_ratio",
                "",
            );
            charts.push(chart);
        }
        crate::seismology::CATALOG_FORMAT => {
            let mut chart = Chart::new(
                "Gutenberg-Richter frequency-magnitude",
                "Magnitude",
                "Cumulative count N(>=M)",
                "magnitude",
            );
            chart.line(
                "Observed",
                rows(result, "fmd_bins"),
                "magnitude",
                "cumulative_count",
                "",
            );
            chart.line(
                "Aki-Utsu MLE fit",
                rows(result, "fmd_bins"),
                "magnitude",
                "predicted_cumulative",
                "",
            );
            charts.push(chart);
        }
        crate::seismology::CRUSTAL_FORMAT => {
            if !rows(result, "travel_times").is_empty() {
                let mut chart = Chart::new(
                    "1D crustal P/S travel-time curves",
                    "Epicentral distance (km)",
                    "Arrival time (s)",
                    "distance-km",
                );
                chart.line(
                    "First P",
                    rows(result, "travel_times"),
                    "distance_km",
                    "tp_s",
                    "",
                );
                chart.line(
                    "First S",
                    rows(result, "travel_times"),
                    "distance_km",
                    "ts_s",
                    "",
                );
                charts.push(chart);
            }
            if let Some(wad) = result.get("wadati") {
                let mut chart =
                    Chart::new("Wadati diagram", "P arrival (s)", "Ts - Tp (s)", "wadati");
                chart.line(
                    "Stations",
                    rows(wad, "stations"),
                    "tp_s",
                    "ts_minus_tp_s",
                    "",
                );
                charts.push(chart);
            }
        }
        crate::seismology::MOMENT_TENSOR_FORMAT => {
            let mut chart = Chart::new(
                "Moment tensor decomposition (%)",
                "Eigenvalue index / component",
                "Percent / Moment",
                "moment",
            );
            let mut pts = Vec::new();
            for (i, (lbl, key)) in [
                (1.0, "iso_percent"),
                (2.0, "clvd_percent"),
                (3.0, "dc_percent"),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(v) = result.get(key).and_then(Value::number) {
                    pts.push(Sample {
                        x: lbl,
                        y: v,
                        error: None,
                        id: format!("Component {} ({key})", i + 1),
                    });
                }
            }
            chart.push("Decomposition (%)", pts, false);
            charts.push(chart);
        }
        crate::geophysics_inv::POTENTIAL_INV_FORMAT => {
            let mut fit = Chart::new(
                "2D potential inversion fit",
                "Station distance (m)",
                "Anomaly",
                "distance",
            );
            fit.line(
                "Observed",
                rows(result, "predicted_stations"),
                "distance_m",
                "observed",
                "",
            );
            fit.line(
                "Predicted",
                rows(result, "predicted_stations"),
                "distance_m",
                "predicted",
                "",
            );
            charts.push(fit);
            let mut lcurve = Chart::new("Tikhonov L-curve", "Data misfit", "Model norm", "l-curve");
            lcurve.line(
                "L-curve",
                rows(result, "l_curve"),
                "data_misfit",
                "model_norm",
                "",
            );
            charts.push(lcurve);
        }
        crate::geophysics_inv::THERMAL_INV_FORMAT => {
            let mut chart = Chart::new(
                "Heat-flow fit vs. holdout stations",
                "Model column",
                "Surface heat flow (mW/m2)",
                "column",
            );
            chart.line(
                "Observed",
                rows(result, "stations"),
                "column",
                "observed_mw_m2",
                "",
            );
            chart.line(
                "Uniform baseline",
                rows(result, "stations"),
                "column",
                "uniform_predicted_mw_m2",
                "",
            );
            chart.line(
                "Heterogeneous inversion",
                rows(result, "stations"),
                "column",
                "heterogeneous_predicted_mw_m2",
                "",
            );
            charts.push(chart);
        }
        crate::tectonics::geodesy::STRAIN_FORMAT => {
            let mut chart = Chart::new(
                "Delaunay triangle maximum shear strain rate",
                "Centroid East (m)",
                "Max shear (per yr)",
                "east",
            );
            chart.line(
                "Triangles",
                rows(result, "triangles"),
                "centroid_east_m",
                "max_shear_per_yr",
                "",
            );
            charts.push(chart);
        }
        crate::tectonics::geodesy::SLIP_INV_FORMAT => {
            let mut chart = Chart::new(
                "Fault patch inverted slip magnitude",
                "Strike (deg)",
                "Slip magnitude (m)",
                "patches",
            );
            chart.line(
                "Patches",
                rows(result, "slip_patches"),
                "strike_deg",
                "slip_magnitude_m",
                "",
            );
            charts.push(chart);
        }
        crate::aqueous::flow2d::FORMAT => {
            let obs = rows(result, "observation_points");
            if let Some(first_obs) = obs.first()
                && !rows(first_obs, "hydrograph").is_empty()
            {
                let mut hydro = Chart::new(
                    "Observation well drawdown hydrograph",
                    "Elapsed time (s)",
                    "Drawdown (m)",
                    "time",
                );
                for o in obs {
                    let name = o.get("name").and_then(Value::text).unwrap_or("Well");
                    hydro.line(name, rows(o, "hydrograph"), "time_s", "drawdown_m", "");
                }
                charts.push(hydro);
            }
            let mut prof = Chart::new(
                "Centerline hydraulic head profile",
                "x (m)",
                "Hydraulic head (m)",
                "x",
            );
            prof.line(
                "Center row head",
                rows(result, "center_profile"),
                "x_m",
                "head_m",
                "",
            );
            charts.push(prof);
        }
        crate::aqueous::transport::KINETIC_FORMAT => {
            let mut chart = Chart::new(
                "Outlet cation breakthrough",
                "Pore volumes",
                "Concentration (mol/m3 water)",
                "pv",
            );
            let bt = rows(result, "outlet_breakthrough");
            chart.line("Na+", bt, "pore_volumes", "Na_mol_m3_water", "");
            chart.line("Ca2+", bt, "pore_volumes", "Ca_mol_m3_water", "");
            chart.line("Mg2+", bt, "pore_volumes", "Mg_mol_m3_water", "");
            charts.push(chart);
        }
        crate::paleomag::DEMAG_FORMAT => {
            let steps = rows(result, "steps");
            let mut zijd = Chart::new(
                "Zijderveld orthogonal demagnetization",
                "Horizontal N/E",
                "Projection",
                "demag",
            );
            zijd.line("Horizontal", steps, "horizontal_x", "horizontal_y", "");
            zijd.line("Vertical", steps, "vertical_x", "vertical_y", "");
            charts.push(zijd);
            let mut decay = Chart::new(
                "Demagnetization intensity decay",
                "Step index",
                "Normalized intensity (M/M0)",
                "step",
            );
            decay.line("M / M0", steps, "index", "normalized_intensity", "");
            charts.push(decay);
        }
        crate::paleomag::DIRECTION_FORMAT => {
            if let Some(ft) = result.get("fold_test") {
                let mut fold = Chart::new(
                    "Tauxe bootstrap fold-test unfolding",
                    "Unfolding (%)",
                    "Principal eigenvalue tau_1",
                    "unfolding",
                );
                fold.line(
                    "tau_1",
                    rows(ft, "unfolding_curve"),
                    "unfolding_percent",
                    "tau1",
                    "",
                );
                charts.push(fold);
            }
            if let Some(vgp) = result.get("vgp_and_paleolatitude")
                && !rows(vgp, "predicted_paleolatitude_curve").is_empty()
            {
                let mut plat = Chart::new(
                    "APWP / EarthByte predicted paleolatitude",
                    "Age (Ma)",
                    "Paleolatitude (deg)",
                    "age",
                );
                plat.line(
                    "Predicted APWP",
                    rows(vgp, "predicted_paleolatitude_curve"),
                    "age_ma",
                    "paleolatitude_deg",
                    "",
                );
                charts.push(plat);
            }
        }
        crate::implicit3d::MODEL_FORMAT => {
            let mut chart = Chart::new(
                "3D implicit horizon mid-Y elevation",
                DISTANCE,
                "Elevation (m)",
                "distance",
            );
            chart.line(
                "Mid-Y horizon",
                rows(result, "mid_y_profile"),
                "distance_m",
                "elevation_m",
                "",
            );
            charts.push(chart);
        }
        crate::implicit3d::SLICE_FORMAT => {
            let mut chart = Chart::new(
                "Oblique 2D cross-section horizons",
                DISTANCE,
                "Elevation (m)",
                "distance",
            );
            for h in rows(result, "horizons") {
                let name = h.get("horizon").and_then(Value::text).unwrap_or("Horizon");
                chart.line(name, rows(h, "points"), "distance_m", "elevation_m", "");
            }
            charts.push(chart);
        }
        crate::spatial_stats::krige3d::FORMAT => {
            let mut chart = Chart::new(
                "3D directional variography",
                "Lag distance (m)",
                "Semivariance",
                "lag",
            );
            for dir in rows(result, "directional_variography") {
                let name = dir.get("name").and_then(Value::text).unwrap_or("Direction");
                chart.line(
                    name,
                    rows(dir, "lags"),
                    "lag_distance_m",
                    "model_semivariance",
                    "",
                );
            }
            charts.push(chart);
        }
        crate::research::consistency::FORMAT => {
            let mut chart = Chart::new(
                "Cross-disciplinary consistency |z| separation",
                "Evaluated pair index",
                "|z| separation (sigma)",
                "index",
            );
            let mut items = Vec::new();
            for row in rows(result, "verified_agreements")
                .iter()
                .chain(rows(result, "quantitative_tensions").iter())
            {
                if let (Some(id), Some(z)) = (
                    row.get("id").and_then(Value::text),
                    row.get("abs_z_score").and_then(Value::number),
                ) {
                    items.push((id.to_owned(), z));
                }
            }
            chart.push(
                "|z| (sigma)",
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (id, z))| Sample {
                        x: i as f64 + 1.0,
                        y: z,
                        error: Some(2.0),
                        id,
                    })
                    .collect(),
                false,
            );
            charts.push(chart);
        }
        _ => return Err("The saved evidence has no interactive chart template.".into()),
    }
    charts.retain(|chart| !chart.series.is_empty());
    if charts.is_empty() {
        return Err(
            "The replay provides no plottable quantities for these chart templates.".into(),
        );
    }
    Ok(charts)
}
