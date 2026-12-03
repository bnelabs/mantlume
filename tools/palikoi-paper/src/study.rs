use crate::{Result, array, number, text};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) fn model_scope(format: &str) -> &'static str {
    match format {
        "mantlume-coupled-transect-result/1" => {
            "The simulation prescribes burial rates, thermal boundary conditions and escape coefficients. The one-dimensional thermal column omits latent heat and lateral transport. Mass closure assesses the numerical bookkeeping. Geological interpretation requires independent pressure, temperature and age constraints."
        }
        "mantlume-metapelite-path-result/1" => {
            "The modeled phase library has a calibration range of 0.20–1.00 GPa and 420–720 °C. The result depends on the prescribed path, water content and ferric-iron fraction. The saved solver status and phase-composition residuals identify numerical limits."
        }
        "mantlume-trace-petrology-result/1" => {
            "The cases hold mineral modes and coefficients constant within each idealized process. Coefficient sensitivity is recorded where the source provides uncertainty. The assumed melt fraction and mineral modes constrain the interpretation."
        }
        _ => {
            "CIPW weights describe the stoichiometric allocation under a dry model. Ferric iron is prescribed as a sensitivity parameter. Independent mineralogical observations are needed to infer modal abundance."
        }
    }
}

pub(crate) fn results(result: &Value, format: &str) -> Result<String> {
    match format {
        "mantlume-coupled-transect-result/1" | "mantlume-metapelite-path-result/1" => {
            let frames = array(result, "/frames")?;
            let mut temp = (f64::INFINITY, f64::NEG_INFINITY);
            let mut pressure = (f64::INFINITY, f64::NEG_INFINITY);
            let mut limits = 0;
            for frame in frames {
                let t = number(frame, "/temperature_c")?;
                let p = number(frame, "/pressure_gpa")?;
                temp = (temp.0.min(t), temp.1.max(t));
                pressure = (pressure.0.min(p), pressure.1.max(p));
                limits += usize::from(frame["equilibrium"] == "search_limit");
            }
            if frames.is_empty() {
                return Err("The replay has no equilibrium steps.".into());
            }
            let mut value = format!(
                "The {} saved states span {:.2}–{:.2} °C and {:.4}–{:.4} GPa. The solver reported a search limit at {} states.",
                frames.len(),
                temp.0,
                temp.1,
                pressure.0,
                pressure.1,
                limits,
            );
            if format == "mantlume-coupled-transect-result/1" {
                let fluid = number(result, "/final_inventory/total_extracted_fluid_kg")?;
                let melt = number(result, "/final_inventory/total_extracted_melt_kg")?;
                let residual = number(result, "/maximum_inventory_residual_kg")?;
                let _ = write!(
                    value,
                    " The run removed {fluid:.6} kg fluid and {melt:.6} kg melt per kg of initial modeled bulk. The maximum component inventory residual was {residual:.2e} kg per initial kg."
                );
            }
            Ok(value)
        }
        "mantlume-trace-petrology-result/1" => {
            let cases = array(result, "/cases")?;
            let mut description =
                format!("The replay evaluated {} partitioning cases.", cases.len());
            for case in cases {
                let label = text(case, "/name")?;
                let fraction = number(case, "/melt_mass_fraction")?;
                let residual = number(case, "/maximum_balance_residual_ppm_initial")?;
                let _ = write!(
                    description,
                    " {label} used a melt mass fraction of {fraction:.4} and a maximum trace-inventory residual of {residual:.2e} mg per kg initial material."
                );
            }
            Ok(description)
        }
        "mantlume-mars-cipw-result/1" => {
            let frames = array(result, "/frames")?;
            let mut description = format!(
                "The replay evaluated {} ferric-iron scenarios.",
                frames.len()
            );
            for frame in frames {
                let ferric = number(frame, "/ferric_iron_fraction")?;
                let plagioclase = number(frame, "/plagioclase_wt_percent")?;
                let _ = write!(
                    description,
                    " At ferric Fe / total Fe = {ferric:.3}, computed plagioclase was {plagioclase:.2} wt%."
                );
            }
            Ok(description)
        }
        _ => Err(format!("No paper results section for {format}.").into()),
    }
}

pub(crate) type Rows = Vec<Vec<String>>;

fn row(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|value| (*value).into()).collect()
}

fn quantity(value: &Value) -> String {
    value
        .as_number()
        .map_or_else(|| "—".into(), ToString::to_string)
}

fn details(result: &Value, fields: &[(&str, &str, &str)]) -> Rows {
    let mut rows = vec![row(&["Parameter", "Value", "Unit"])];
    for (path, label, unit) in fields {
        if let Some(value) = result.pointer(path).filter(|value| value.is_number()) {
            rows.push(vec![(*label).into(), quantity(value), (*unit).into()]);
        }
    }
    rows
}

fn measured(evidence: &Value) -> Result<Rows> {
    let assay = &evidence["project"]["assay"]["record"]["attributes"]["assay"];
    let measurements = &assay["measurements"];
    let units = match text(measurements, "/units")? {
        "wt_percent" => "wt%",
        "ppm" => "ppm (mg/kg)",
        units => units,
    };
    let uncertainty = &assay["uncertainty"][match units {
        "wt%" if assay["uncertainty"]["wt_percent"].is_object() => "wt_percent",
        "wt%" => "oxide_wt_percent",
        _ => "ppm",
    }];
    let mut rows = vec![row(&[
        "Component",
        "Published value",
        "Unit",
        "Reported uncertainty",
        "Treatment",
    ])];
    for (key, treatment) in [
        ("values", "In modeled assay"),
        ("excluded_wt_percent", "Recorded separately"),
    ] {
        if let Some(readings) = measurements[key].as_object() {
            for (name, value) in readings {
                rows.push(vec![
                    name.clone(),
                    quantity(value),
                    units.into(),
                    quantity(&uncertainty[name]),
                    treatment.into(),
                ]);
            }
        }
    }
    Ok(rows)
}

pub(crate) fn tables(evidence: &Value) -> Result<BTreeMap<&'static str, Rows>> {
    if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
        return Ok(BTreeMap::new());
    }
    let result = &evidence["project"]["simulation"];
    let request = &result["request"];
    let format = text(result, "/format")?;
    let mut tables = BTreeMap::from([("assay", measured(evidence)?)]);
    if let Some(hypotheses) = evidence
        .pointer("/hypothesis_comparison/hypotheses")
        .and_then(Value::as_array)
    {
        let mut comparison = vec![row(&[
            "Hypothesis",
            "Phase F1",
            "Mode RMSE (wt%)",
            "Mode RMSE (vol%)",
            "EPMA χ²",
            "Age χ²",
        ])];
        for hypothesis in hypotheses {
            let metrics = &hypothesis["metrics"];
            comparison.push(vec![
                format!(
                    "{} · {}",
                    text(hypothesis, "/id")?,
                    text(hypothesis, "/statement")?
                ),
                quantity(&metrics["phase_presence_f1"]),
                quantity(&metrics["phase_mode_rmse_wt_percent"]),
                quantity(&metrics["phase_mode_rmse_solid_vol_percent"]),
                quantity(&metrics["epma_chi_square"]),
                quantity(&metrics["cooling_age_chi_square"]),
            ]);
        }
        tables.insert("hypothesis-comparison", comparison);
        let mut inference = vec![row(&[
            "Hypothesis",
            "Fit WAIC",
            "Largest split R̂",
            "Smallest ESS",
            "Held-out log predictive density",
        ])];
        let diagnostic =
            |value: Option<f64>| value.map_or_else(|| "—".into(), |number| format!("{number:.3}"));
        for hypothesis in hypotheses {
            let Some(fit) = hypothesis.pointer("/bayesian/inference") else {
                continue;
            };
            let extreme = |key: &str, largest: bool| {
                diagnostic(
                    fit.pointer("/sampler/parameters")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|row| row[key].as_f64())
                        .reduce(if largest { f64::max } else { f64::min }),
                )
            };
            inference.push(vec![
                text(hypothesis, "/id")?.into(),
                diagnostic(fit["fit_waic"].as_f64()),
                extreme("split_r_hat", true),
                extreme("autocorrelation_ess", false),
                diagnostic(fit["held_out_log_predictive_density"].as_f64()),
            ]);
        }
        if inference.len() > 1 {
            tables.insert("hypothesis-inference", inference);
        }
    }
    let mut region = vec![row(&[
        "Installed source and layer",
        "Native scale",
        "Nearby point records",
        "Anchor lookup",
    ])];
    if let Some(layers) = evidence
        .pointer("/study_area/layers")
        .and_then(Value::as_array)
    {
        for source in layers {
            let layer = &source["layer"];
            let count = source["matching_points"]
                .as_u64()
                .or_else(|| source["matching_points"].as_f64().map(|n| n as u64))
                .unwrap_or(0);
            let shown = source["points"].as_array().map_or(0, Vec::len);
            let coverage = match (count, shown as u64) {
                (0, _) => "—".into(),
                (count, shown) if count == shown => count.to_string(),
                (count, shown) => format!("{shown} of {count} included"),
            };
            let anchor = &source["anchor_query"];
            let hit = if anchor.is_null() {
                "—".into()
            } else if anchor["value"].is_number() {
                format!("{} {}", quantity(&anchor["value"]), text(anchor, "/units")?)
            } else if let Some(records) = anchor.as_array() {
                format!("{} mapped units", records.len())
            } else {
                "Nearest mapped feature".into()
            };
            region.push(vec![
                format!("{} / {}", text(source, "/pack")?, text(layer, "/title")?),
                text(layer, "/scale")?.into(),
                coverage,
                hit,
            ]);
        }
    }
    if region.len() > 1 {
        tables.insert("region", region);
    }
    let parameters = details(
        request,
        &[
            (
                "/conditions/h2o_g_per_100g_dry",
                "Retained H₂O",
                "g per 100 g dry rock",
            ),
            (
                "/conditions/fe3_fraction",
                "Ferric iron fraction",
                "fraction",
            ),
            ("/burial_history/initial_age_ma", "Initial age", "Ma"),
            (
                "/burial_history/maximum_equilibrium_step_myr",
                "Maximum equilibrium step",
                "Myr",
            ),
            (
                "/burial_history/maximum_thermal_step_myr",
                "Maximum thermal step",
                "Myr",
            ),
            (
                "/thermal_column/surface_temperature_c",
                "Surface boundary temperature",
                "°C",
            ),
            (
                "/thermal_column/base_temperature_c",
                "Basal boundary temperature",
                "°C",
            ),
            ("/thermal_column/depth_km", "Thermal column depth", "km"),
            ("/thermal_column/cells", "Thermal cells", "count"),
            (
                "/thermal_column/conductivity_w_m_k",
                "Thermal conductivity",
                "W/(m K)",
            ),
            (
                "/thermal_column/volumetric_heat_capacity_j_m3_k",
                "Volumetric heat capacity",
                "J/(m³ K)",
            ),
            (
                "/thermal_column/surface_heat_production_uw_m3",
                "Surface heat production",
                "µW/m³",
            ),
            (
                "/thermal_column/heat_production_scale_km",
                "Heat production e-folding depth",
                "km",
            ),
            (
                "/extraction/fluid_rate_per_myr",
                "Fluid escape coefficient",
                "per Myr",
            ),
            (
                "/extraction/melt_rate_per_myr",
                "Melt escape coefficient",
                "per Myr",
            ),
            (
                "/steps_per_segment",
                "Saved steps per path segment",
                "count",
            ),
        ],
    );
    if parameters.len() > 1 {
        tables.insert("parameters", parameters);
    }
    for (path, key, columns) in [
        (
            "/burial_history/knots",
            "history",
            [
                ("elapsed_myr", "Elapsed time (Myr)"),
                ("depth_km", "Depth (km)"),
            ]
            .as_slice(),
        ),
        (
            "/path/knots",
            "path",
            [
                ("elapsed_myr", "Elapsed time (Myr)"),
                ("pressure_gpa", "Pressure (GPa)"),
                ("temperature_c", "Temperature (°C)"),
            ]
            .as_slice(),
        ),
        (
            "/overburden/layers",
            "overburden",
            [
                ("base_km", "Layer base (km)"),
                ("density_kg_m3", "Density (kg/m³)"),
            ]
            .as_slice(),
        ),
    ] {
        if let Some(values) = request.pointer(path).and_then(Value::as_array) {
            let mut rows: Rows = vec![columns.iter().map(|column| column.1.to_owned()).collect()];
            for value in values {
                rows.push(
                    columns
                        .iter()
                        .map(|(key, _)| quantity(&value[key]))
                        .collect(),
                );
            }
            if rows.len() > 1 && rows[1..].iter().flatten().any(|value| value != "—") {
                tables.insert(key, rows);
            }
        }
    }
    if matches!(
        format,
        "mantlume-coupled-transect-result/1" | "mantlume-metapelite-path-result/1"
    ) {
        let frames = array(result, "/frames")?;
        let peak = frames
            .iter()
            .enumerate()
            .filter_map(|(i, row)| row["temperature_c"].as_f64().map(|t| (i, t)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let mut rows = vec![row(&[
            "Saved state",
            "Step index",
            "Elapsed time (Myr)",
            "Temperature (°C)",
            "Pressure (GPa)",
            "Solver status",
        ])];
        let mut selected = BTreeMap::new();
        for (i, label) in [
            (0, "Initial"),
            (peak, "Peak temperature"),
            (frames.len().saturating_sub(1), "Final"),
        ] {
            selected.entry(i).or_insert_with(Vec::new).push(label);
        }
        for (i, labels) in selected {
            if let Some(frame) = frames.get(i) {
                let display = |key: &str, places| {
                    frame[key]
                        .as_f64()
                        .map_or_else(|| "—".into(), |value| format!("{value:.places$}"))
                };
                rows.push(vec![
                    labels.join(", "),
                    i.to_string(),
                    display("elapsed_myr", 3),
                    display("temperature_c", 2),
                    display("pressure_gpa", 4),
                    frame["equilibrium"]
                        .as_str()
                        .unwrap_or("—")
                        .replace('_', " "),
                ]);
            }
        }
        tables.insert("results", rows);
    } else if format == "mantlume-trace-petrology-result/1" {
        let mut rows = vec![row(&[
            "Case",
            "Melt mass fraction",
            "Maximum residual (ppm initial)",
        ])];
        for case in array(result, "/cases")? {
            rows.push(vec![
                text(case, "/name")?.into(),
                quantity(&case["melt_mass_fraction"]),
                quantity(&case["maximum_balance_residual_ppm_initial"]),
            ]);
        }
        tables.insert("results", rows);
    } else if format == "mantlume-mars-cipw-result/1" {
        let mut rows = vec![row(&[
            "Ferric Fe / total Fe",
            "Plagioclase (wt%)",
            "Feldspar anorthite (mol%)",
        ])];
        for frame in array(result, "/frames")? {
            rows.push(vec![
                quantity(&frame["ferric_iron_fraction"]),
                quantity(&frame["plagioclase_wt_percent"]),
                quantity(&frame["plagioclase_an_mol_percent"]),
            ]);
        }
        tables.insert("results", rows);
    }
    Ok(tables)
}
