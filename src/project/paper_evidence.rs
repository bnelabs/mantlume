mod history;
mod map;

use super::{migrate, transect_csv};
use crate::data::Body;
use crate::experiment::{Coordinate, field, label, locate};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::{Dataset, Extent, Kind, Pack, sha256_hex};
use crate::{mars_norm, metabasite, metapelite, petrology};
use std::io::Write as _;
use std::path::Path;

const FORMAT: &str = "palikoi-paper-evidence/1";
const ANALYSIS_FORMAT: &str = "palikoi-analysis-evidence/1";
const METHODS: &str = "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Methods.md";
const BASINS: &str =
    "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Stratigraphy-and-Basins.md";
const M0027A_PICKS: &str = "https://doi.org/10.1594/PANGAEA.761245";
pub(crate) const DEFAULT_RADIUS_KM: f64 = 25.0;

fn citation(key: &str, text: &str, url: &str, terms: Value) -> Value {
    Value::object([
        ("key", key.into()),
        ("citation", text.into()),
        ("url", url.into()),
        ("terms", terms),
    ])
}

fn cite_source(references: &mut Vec<Value>, key: &str, source: &str) {
    for item in source.split_whitespace() {
        let url = item.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | ',' | '.' | ';'));
        if !(url.starts_with("https://doi.org/") || url.starts_with("https://hdl.handle.net/"))
            || references
                .iter()
                .any(|item| item.get("url").and_then(Value::text) == Some(url))
        {
            continue;
        }
        let text = if url == "https://doi.org/10.1093/petrology/25.4.894" {
            "England and Thompson (1984), Pressure–temperature–time paths of regional metamorphism I. Journal of Petrology 25, 894–928"
        } else {
            source
                .trim_end()
                .trim_end_matches(url)
                .trim()
                .trim_end_matches('.')
        };
        references.push(citation(key, text, url, Value::Null));
    }
}

fn equation(name: &str, latex: &str, basis: &str) -> Value {
    Value::object([
        ("name", name.into()),
        ("latex", latex.into()),
        ("basis", basis.into()),
    ])
}

fn equilibrium() -> Value {
    equation(
        "Constrained Gibbs energy minimum",
        r"\min_{\mathbf{m}\geq 0}\left(\sum_i m_i g_i\right),\quad A\mathbf{m}=\mathbf{b}",
        "The minimization is subject to the component balance on the right. At each pressure and temperature, A contains the component abundances of the candidate phase compositions, m their nonnegative bulk mass fractions and b the modeled bulk. Each g is a specific Gibbs energy.",
    )
}

fn model(
    format: &str,
    energetic: bool,
) -> Result<(&'static str, &'static str, Vec<Value>), String> {
    match format {
        metapelite::coupled::RESULT_FORMAT => {
            let mut equations = vec![
                equation(
                    "Lithostatic pressure",
                    r"P(z)=P_s+g\sum_i \rho_i\Delta z_i",
                    "Density rho (kg per cubic metre) and intercepted thickness (m) belong to each specified overburden layer. The pressure on this equation's SI basis is converted from Pa to GPa for the solver.",
                ),
                equation(
                    "Transient heat transport",
                    r"C\left(\frac{\partial T}{\partial t}+v\frac{\partial T}{\partial z}\right)=k\frac{\partial^2 T}{\partial z^2}+A(z)",
                    "The vertical coordinate z and velocity v are positive downward. C is volumetric heat capacity, k is conductivity, and A is volumetric heat production. The inputs record the column parameters and boundary conditions.",
                ),
                equilibrium(),
            ];
            if energetic {
                equations.extend([
                    equation(
                        "Component mass balance with isolated cores",
                        r"m_{0,j}=m_{r,j}(t)+m_{g,j}(t)+m_{f,j}(t)+m_{m,j}(t)+r_j(t)",
                        "Every component is measured per kg of initial modeled wet bulk. The reactive matrix, isolated garnet cores, cumulative fluid and cumulative melt share that mass ledger.",
                    ),
                    equation(
                        "Gibbs–Helmholtz phase enthalpy",
                        r"H=G-T\left(\frac{\partial G}{\partial T}\right)_{P}",
                        "Absolute temperature is in kelvin. The molar enthalpy includes the calibrated standard-state and excess terms. Fluid and melt heat export uses the inlet-to-receiver enthalpy difference.",
                    ),
                    equation(
                        "Interval energy balance",
                        r"\Delta U=Q_{c}+Q_{a}+Q_{r}+Q_{x}+Q_{f}+Q_{m}+r_{E}",
                        "Column storage change balances conductive and advective boundary exchange, radiogenic heating, reaction heat, and extracted fluid and melt energy in joules per square metre. The final term is the reported residual.",
                    ),
                ]);
                Ok((
                    "Transient burial, phase energetics and extraction",
                    "The prescribed burial history sets lithostatic pressure. The thermal column advances before each Gibbs minimization. Enabled phase enthalpy terms then update the column for the next interval. The reactive matrix records removed fluid and melt and any isolated garnet cores.",
                    equations,
                ))
            } else {
                equations.push(equation(
                    "Component mass balance",
                    r"m_{0,j}=m_{r,j}(t)+m_{f,j}(t)+m_{m,j}(t)+r_j(t)",
                    "Each component j is counted per kg of initial modeled bulk. Palikoi preserves the retained mass, cumulative escaped fluid, cumulative escaped melt and closure residual.",
                ));
                Ok((
                    "Transient burial and extraction",
                    "A prescribed burial history sets lithostatic pressure. The thermal solver follows conduction, advection and internal heating. Each Gibbs calculation uses the composition retained after the preceding extraction step. Escape coefficients and burial history are scenario inputs.",
                    equations,
                ))
            }
        }
        metapelite::RESULT_FORMAT => Ok((
            "Whole-rock metapelite phase equilibria",
            "The equilibrium model evaluates the measured oxide composition after explicit preparation of water and iron. The saved pressure and temperature path supplies independent states. Reported phase weights use the modeled wet bulk.",
            vec![equilibrium()],
        )),
        metabasite::RESULT_FORMAT => Ok((
            "Fixed-bulk metabasite equilibrium",
            "The prescribed pressure and temperature states sample the pinned equilibrium grid at a fixed bulk composition. Phase proportions at unresolved boundaries are kept missing.",
            vec![equilibrium()],
        )),
        petrology::RESULT_FORMAT => Ok((
            "Modal trace-element partitioning",
            "The trace-element calculation uses a prescribed mineral assemblage, modal fractions, mineral–melt partition coefficients and melt fraction. The scenario identifies the selected process and its calibration source.",
            vec![equation(
                "Modal bulk partition coefficient",
                r"D_j=\sum_i \phi_i D_{ij}",
                "For trace element j the dimensionless bulk coefficient is the weighted sum of the mineral–melt coefficients. The phase fractions are on the normalized modal-mass basis.",
            )],
        )),
        mars_norm::RESULT_FORMAT => Ok((
            "Dry normative mineralogy",
            "The saved APXS oxide analysis is prepared on the specified dry basis with explicit ferric iron. The CIPW allocation yields normative mineral masses for the idealized composition.",
            vec![equation(
                "Normative mass fraction",
                r"w_i=100\,\frac{m_i}{M_{\mathrm{dry}}+M_{\mathrm{O}}}",
                "Each allocated normative mineral mass is divided by the sum of modeled dry oxides and the extra oxygen implied by the selected ferric-iron split.",
            )],
        )),
        _ => Err(format!("Paper evidence is unavailable for {format}.")),
    }
}

pub(crate) fn windows(site: Coordinate, angular: f64) -> Vec<Extent> {
    let lat = site.lat.to_radians();
    let south = (site.lat - angular.to_degrees()).max(-90.0);
    let north = (site.lat + angular.to_degrees()).min(90.0);
    let window = |west, east| Extent {
        west,
        south,
        east,
        north,
    };
    if south <= -90.0 || north >= 90.0 {
        return vec![window(-180.0, 180.0)];
    }
    let spread = (angular.sin() / lat.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let west = site.lon - spread;
    let east = site.lon + spread;
    if west < -180.0 {
        vec![window(-180.0, east), window(west + 360.0, 180.0)]
    } else if east > 180.0 {
        vec![window(west, 180.0), window(-180.0, east - 360.0)]
    } else {
        vec![window(west, east)]
    }
}

fn area(
    project: &Value,
    installed: &[&Pack],
    radius_km: f64,
    references: &mut Vec<Value>,
) -> Result<Value, String> {
    let assay = field(project, "assay")?;
    let site = locate(field(assay, "location")?)?;
    let name = label(field(project, "setup")?, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(name))
        .ok_or("Unknown study body.")?;
    let radius = body.map_radius_m();
    let target = Vec3::from_geo(site.lat, site.lon);
    let views = windows(site, radius_km * 1000.0 / radius);
    let mut layers = Vec::new();
    let mut considered = 0usize;
    let mut remaining_bytes = 4_000_000usize;
    let mut packs: Vec<_> = installed
        .iter()
        .copied()
        .filter(|pack| pack.body == body)
        .collect();
    packs.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
    for pack in &packs {
        for layer in &pack.layers {
            considered += 1;
            let mut points = Vec::new();
            let mut matched = 0;
            let mut anchor = Value::Null;
            let mut neighboring = Vec::new();
            let mut relief = Value::Null;
            match layer.dataset()? {
                Dataset::Vector(vector) if vector.kind == Kind::Points => {
                    let mut located = Vec::new();
                    for feature in vector.visible(&views) {
                        if let Some((lon, lat, distance)) = feature
                            .parts
                            .iter()
                            .flat_map(|part| vector.coordinates(part))
                            .map(|(lon, lat)| {
                                let point = Vec3::from_geo(lat, lon);
                                (
                                    lon,
                                    lat,
                                    radius * target.cross(point).norm().atan2(target.dot(point)),
                                )
                            })
                            .min_by(|a, b| a.2.total_cmp(&b.2))
                            .filter(|item| item.2 <= radius_km * 1000.0)
                        {
                            located.push((distance, lon, lat, feature));
                        }
                    }
                    matched = located.len();
                    located.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.3.id.cmp(&b.3.id)));
                    for (distance, lon, lat, feature) in located {
                        let row = Value::object([
                            ("distance_m", ((distance * 1000.0).round() / 1000.0).into()),
                            ("latitude", lat.into()),
                            ("longitude", lon.into()),
                            ("record", vector.properties(feature)),
                        ]);
                        let size = row.encode().len();
                        if size > remaining_bytes {
                            break;
                        }
                        remaining_bytes -= size;
                        points.push(row);
                    }
                }
                Dataset::Grid(_) | Dataset::Vector(_) => {
                    let at = layer.at(site.lat, site.lon)?;
                    match at.get("data") {
                        None | Some(Value::Null) => {}
                        Some(Value::Array(records)) if records.is_empty() => {}
                        Some(data) if data.get("value") == Some(&Value::Null) => {}
                        Some(data) => anchor = data.clone(),
                    }
                    match layer.dataset()? {
                        Dataset::Vector(vector)
                            if matches!(vector.kind, Kind::Areas | Kind::Lines) =>
                        {
                            for feature in vector.visible(&views).into_iter().take(24) {
                                let record = vector.properties(feature);
                                let size = record.encode().len();
                                if size > remaining_bytes {
                                    break;
                                }
                                remaining_bytes -= size;
                                neighboring.push(record);
                            }
                        }
                        Dataset::Grid(grid)
                            if grid.quantity.as_deref() == Some("surface-elevation")
                                || (pack.id == "earth-relief-etopo2"
                                    && layer.id == "etopo2-elevation") =>
                        {
                            let angle = radius_km * 1000.0 / radius;
                            let mut values = Vec::new();
                            for y in -3_i32..=3 {
                                for x in -3_i32..=3 {
                                    if x * x + y * y > 9 {
                                        continue;
                                    }
                                    let latitude =
                                        site.lat + angle.to_degrees() * f64::from(y) / 3.0;
                                    let longitude = site.lon
                                        + angle.to_degrees() * f64::from(x)
                                            / (3.0 * site.lat.to_radians().cos().max(0.001));
                                    if let Some(value) = grid.sample(
                                        latitude,
                                        (longitude + 180.0).rem_euclid(360.0) - 180.0,
                                    ) {
                                        values.push(value);
                                    }
                                }
                            }
                            if !values.is_empty() {
                                relief = Value::object([
                                    ("sampling", "29 positions on a site-centered local east/north lattice, with missing values omitted".into()),
                                    ("datum", grid.datum.as_str().into()),
                                    ("sample_count", (values.len() as f64).into()),
                                    ("minimum_m", values.iter().copied().fold(f64::INFINITY, f64::min).into()),
                                    ("maximum_m", values.iter().copied().fold(f64::NEG_INFINITY, f64::max).into()),
                                ]);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if matched == 0
                && anchor == Value::Null
                && neighboring.is_empty()
                && relief == Value::Null
            {
                continue;
            }
            let cite_id = if let Some(record) = references.iter().find(|record| {
                record.get("url").and_then(Value::text) == Some(layer.source_url.as_str())
            }) {
                label(record, "key")?.to_owned()
            } else {
                let id = format!("context-{}", layers.len() + 1);
                references.push(citation(
                    &id,
                    &layer.source,
                    &layer.source_url,
                    layer.license.as_str().into(),
                ));
                id
            };
            layers.push(Value::object([
                ("pack", pack.id.as_str().into()),
                ("version", pack.version.as_str().into()),
                ("manifest_sha256", pack.manifest_sha256().into()),
                ("layer_sha256", layer.digest()?.into()),
                ("layer", layer.metadata()?),
                ("reference_id", cite_id.into()),
                ("anchor_query", anchor),
                ("matching_points", (matched as f64).into()),
                ("points", Value::Array(points)),
                ("nearby_map_features", Value::Array(neighboring)),
                ("sampled_relief", relief),
            ]));
        }
    }
    let map = map::site_map(project, site, radius, radius_km, &packs, &layers)?;
    Ok(Value::object([
        ("body", body.name().into()),
        ("latitude", site.lat.into()),
        ("longitude", site.lon.into()),
        ("radius_km", radius_km.into()),
        ("reference_sphere_radius_m", radius.into()),
        ("layers_considered", (considered as f64).into()),
        ("layers", Value::Array(layers)),
        ("map", map),
    ]))
}

pub(crate) fn viewer_map(project: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let area = area(project, installed, DEFAULT_RADIUS_KM, &mut Vec::new())?;
    Ok(field(&area, "map")?.clone())
}

pub(crate) fn build(saved: &Value, installed: &[&Pack], radius_km: f64) -> Result<Value, String> {
    if !(0.1..=500.0).contains(&radius_km) {
        return Err("Choose a study-area radius between 0.1 and 500 km.".into());
    }
    let project = migrate(saved, installed)?;
    let result = field(&project, "simulation")?;
    let format = label(result, "format")?;
    let energetic =
        result.get("model").and_then(Value::text) == Some(metapelite::coupled::ENERGETIC_MODEL);
    let (title, summary, equations) = model(format, energetic)?;
    let mut tables = Vec::new();
    if format == metapelite::coupled::RESULT_FORMAT {
        for (name, table) in [
            ("trajectory", transect_csv::Table::Trajectory),
            ("phases", transect_csv::Table::Phases),
            ("components", transect_csv::Table::Components),
        ] {
            tables.push((name, transect_csv::encode(&project, table)?.into()));
        }
    }
    let mut references = Vec::new();
    for key in ["assay", "formation", "terrain"] {
        if let Some(record) = project.get(key) {
            let layer = field(field(record, "source")?, "layer")?;
            references.push(citation(
                key,
                label(layer, "source")?,
                label(layer, "source_url")?,
                field(layer, "license")?.clone(),
            ));
        }
    }
    references.push(citation(
        "methods",
        "Palikoi model methods and numerical contracts",
        METHODS,
        Value::Null,
    ));
    if let Some(source) = result.get("benchmark_source").and_then(Value::text) {
        cite_source(&mut references, "method_source", source);
    }
    if let Some(request) = result.get("request") {
        if let Some(Value::Array(entries)) = request.get("partition_data") {
            for entry in entries {
                if let Some(source) = entry.get("source").and_then(Value::text) {
                    cite_source(&mut references, "method_source", source);
                }
            }
        }
        for key in [
            "burial_history",
            "conditions",
            "thermal_column",
            "overburden",
            "extraction",
            "thermal_coupling",
        ] {
            if let Some(source) = request
                .get(key)
                .and_then(|item| item.get("source"))
                .and_then(Value::text)
            {
                cite_source(&mut references, "method_source", source);
            }
        }
    }
    if matches!(
        format,
        metapelite::RESULT_FORMAT | metapelite::coupled::RESULT_FORMAT
    ) {
        references.extend([
            citation("thermodynamics", "Holland and Powell (2011), An improved and extended internally consistent thermodynamic dataset for phases of petrological interest.", "https://doi.org/10.1111/j.1525-1314.2010.00923.x", Value::Null),
            citation("equilibrium", "Riel et al. (2022), MAGEMin, an efficient Gibbs energy minimizer. Geochemistry, Geophysics, Geosystems 23, e2022GC010427.", "https://doi.org/10.1029/2022GC010427", Value::Null),
        ]);
    }
    let mut study_area = area(&project, installed, radius_km, &mut references)?;
    if let Some(history) = history::regional(&project, &study_area, installed, &mut references)?
        && let Value::Object(fields) = &mut study_area
    {
        fields.insert("geological_history".into(), history);
    }
    let area_sha256 = sha256_hex(study_area.encode().as_bytes());
    Ok(Value::object([
        ("format", FORMAT.into()),
        (
            "generator",
            format!("Palikoi {}", env!("CARGO_PKG_VERSION")).into(),
        ),
        (
            "source_project_canonical_sha256",
            sha256_hex(saved.encode().as_bytes()).into(),
        ),
        (
            "pinned_project_canonical_sha256",
            sha256_hex(project.encode().as_bytes()).into(),
        ),
        ("project", project),
        ("study_area", study_area),
        ("study_area_sha256", area_sha256.into()),
        ("references", Value::Array(references)),
        ("summary", title.into()),
        ("method_description", summary.into()),
        ("equations", Value::Array(equations)),
        ("tables", Value::object(tables)),
    ]))
}

pub(crate) fn comparison(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    if label(saved, "format")? != super::study::COMPARISON {
        return Err("Supply a saved hypothesis comparison receipt.".into());
    }
    let comparison = super::study::replay(saved, installed)?;
    let baseline = field(&comparison, "original_project")?;
    let Value::Object(mut evidence) = build(baseline, installed, DEFAULT_RADIUS_KM)? else {
        return Err("Missing manuscript evidence.".into());
    };
    evidence.insert(
        "hypothesis_comparison_sha256".into(),
        crate::packs::sha256_hex(comparison.encode().as_bytes()).into(),
    );
    evidence.insert("hypothesis_comparison".into(), comparison);
    Ok(Value::Object(evidence))
}

pub(crate) fn analysis(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let format = label(saved, "format")?;
    let mut experiment_sources = Vec::new();
    let (rebuilt, summary, method, method_url) = match format {
        crate::geochronology::SUMMARY
        | crate::geochronology::COMPARE
        | crate::geochronology::CONCORDIA
        | crate::geochronology::LUHF => (
            crate::geochronology::replay(saved)?,
            "Geochronology and isotope evidence",
            "The verified calculation retains the reported analytical inputs, age or isotope units and method settings.",
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Geochronology.md",
        ),
        crate::gibbs::MB | crate::gibbs::IG => {
            let rebuilt = crate::gibbs::run(field(saved, "request")?)?;
            if rebuilt.get("request_sha256") != saved.get("request_sha256")
                || rebuilt.get("result") != saved.get("result")
            {
                return Err("The Gibbs analysis differs from the archived calculation.".into());
            }
            (
                rebuilt,
                "Live Gibbs equilibrium",
                "The Gibbs minimum uses the explicit bulk, thermodynamic calibration, and pressure–temperature path.",
                METHODS,
            )
        }
        crate::stratigraphy::backstrip::FORMAT => (
            super::study::replay(saved, installed)?,
            "Basin subsidence by backstripping",
            "Sediment layers were decompacted by preserving solid thickness. The Airy calculation removes the local sediment and water loads using the specified densities. The archived request records the depth, age, lithology, paleowater and eustatic assumptions.",
            BASINS,
        ),
        metabasite::RESULT_FORMAT
        | metapelite::RESULT_FORMAT
        | metapelite::coupled::RESULT_FORMAT
        | mars_norm::RESULT_FORMAT
        | petrology::RESULT_FORMAT
        | crate::whole_rock::RESULT_FORMAT
        | crate::metamorphic::RESULT_FORMAT
        | "mantlume-calcite-experiment-result/1"
        | "mantlume-sulfate-experiment-result/1"
        | "mantlume-toluca-assay-mixing-result/1" => {
            let request = field(saved, "request")?;
            let rebuilt = crate::experiment::replay_with_math(
                request,
                installed.iter().copied(),
                super::saved_math(request, saved)?,
            )?;
            if let Some(path) = super::difference(Some(saved), Some(&rebuilt), 0.0) {
                return Err(format!(
                    "The archived experiment differs from replay at {path}."
                ));
            }
            for key in ["assay", "bulk", "path", "local_equilibrium_grid"] {
                if let Some(source) = request
                    .get(key)
                    .and_then(|input| input.get("source"))
                    .and_then(Value::text)
                {
                    cite_source(
                        &mut experiment_sources,
                        &format!("analysis-source-{key}"),
                        source,
                    );
                }
            }
            let energetic = saved.get("model").and_then(Value::text)
                == Some(metapelite::coupled::ENERGETIC_MODEL);
            let (summary, method, _) = model(format, energetic).unwrap_or((
                format,
                "The experiment was replayed from the archived request with its recorded source observations and model settings.",
                Vec::new(),
            ));
            (rebuilt, summary, method, METHODS)
        }
        _ => {
            let workflow = crate::research::WORKFLOWS
                .iter()
                .find(|entry| entry.format == format);
            let summary = workflow.map_or(format, |entry| entry.tool);
            let method = workflow.map_or(
                "The archived study receipt was verified by replay.",
                |entry| entry.description,
            );
            let rebuilt = super::study::replay(saved, installed)?;
            (rebuilt, summary, method, METHODS)
        }
    };
    let mut references = vec![citation(
        "methods",
        "Palikoi scientific methods",
        method_url,
        Value::Null,
    )];
    references.extend(experiment_sources);
    if format == crate::cross_section::SECTION {
        cite_section(field(&rebuilt, "result")?, &mut references)?;
    } else if format == crate::cross_section::ASSEMBLY {
        cite_section(
            field(field(&rebuilt, "result")?, "section")?,
            &mut references,
        )?;
        cite_source(
            &mut references,
            "talwani-section",
            "Talwani, Worzel and Landisman (1959), Rapid gravity computations for two-dimensional bodies. https://doi.org/10.1029/JZ064i001p00049",
        );
    }
    if let Some(source) = rebuilt.get("request").and_then(|r| r.get("source")) {
        if let Some(text) = source.text() {
            cite_source(&mut references, "analysis-source", text);
            if format == crate::stratigraphy::backstrip::FORMAT
                && text.contains("PANGAEA.761245")
                && !references
                    .iter()
                    .any(|row| row.get("url").and_then(Value::text) == Some(M0027A_PICKS))
            {
                references.push(citation(
                    "m0027a-depth",
                    "Expedition 313 Scientists (2010), correlation of seismic sequence boundaries to core surfaces, IODP Hole 313-M0027A",
                    M0027A_PICKS,
                    "CC BY 3.0".into(),
                ));
            }
        } else if let Some(url) = source
            .get("citation_url")
            .or_else(|| source.get("source_url"))
            .and_then(Value::text)
            && url.starts_with("https://")
        {
            let title = source
                .get("citation")
                .or_else(|| source.get("title"))
                .and_then(Value::text)
                .unwrap_or("Analytical source");
            references.push(citation("analysis-source", title, url, Value::Null));
        }
    }
    let history = history::analytical(&rebuilt, &mut references)?;
    let mut evidence = analysis_evidence(rebuilt, summary, method, references, Vec::new());
    if let (Some(history), Value::Object(fields)) = (history, &mut evidence) {
        fields.insert(
            "geological_history_sha256".into(),
            sha256_hex(history.encode().as_bytes()).into(),
        );
        fields.insert("geological_history".into(), history);
    }
    Ok(evidence)
}

fn cite_section(section: &Value, references: &mut Vec<Value>) -> Result<(), String> {
    let mut include = |source: &str, url: &str, terms: Value| {
        if !references
            .iter()
            .any(|item| item.get("url").and_then(Value::text) == Some(url))
        {
            let key = format!("analysis-source-{}", references.len());
            references.push(citation(&key, source, url, terms));
        }
    };
    let terrain = field(section, "terrain_source")?;
    let layers = ["survey_sections", "borehole_sections"]
        .into_iter()
        .flat_map(|name| super::study::rows(section, name))
        .filter_map(|row| row.get("source"));
    let faults = super::study::rows(section, "mapped_fault_crossings")
        .iter()
        .filter_map(|row| row.get("layer"));
    for source in std::iter::once(terrain).chain(layers).chain(faults) {
        let layer = field(source, "layer")?;
        include(
            label(layer, "source")?,
            label(layer, "source_url")?,
            field(layer, "license")?.clone(),
        );
    }
    for hole in super::study::rows(section, "borehole_sections")
        .iter()
        .flat_map(|row| super::study::rows(row, "columns"))
        .filter(|row| row.get("core_source").is_some())
        .take(64)
    {
        for key in ["core_source", "boundary_source"] {
            let table = field(hole, key)?;
            // Publisher citations end with the DOI already stored separately.
            let url = label(table, "url")?;
            let text = label(table, "citation")?.trim_end_matches(url).trim_end();
            include(text, url, crate::packs::subsurface::LICENSE.into());
        }
    }
    Ok(())
}

pub(crate) fn quality(input: &Path, installed: &[&Pack]) -> Result<Value, String> {
    let report = crate::qa::audit(input, installed)?;
    let titles = [
        (
            "Analytical closure and charge balance",
            "Distributions of compatible oxide totals and aqueous charge-balance errors.",
        ),
        (
            "Missingness and censoring",
            "Sample-level matrix of observed, censored, missing and invalid records.",
        ),
        (
            "Compositional diagnostics",
            "CLR PCA and robust Mahalanobis Q–Q comparison.",
        ),
        (
            "Bivariate screening",
            "Harker or duplicate-precision screening across comparable measurements.",
        ),
        (
            "Spatial integrity",
            "Sample positions with location and map-unit flags.",
        ),
    ];
    let figures = crate::qa::plot_files(&report)?
        .into_iter()
        .zip(titles)
        .map(|((name, svg), (title, caption))| {
            Value::object([
                ("name", name.into()),
                ("title", title.into()),
                ("caption", caption.into()),
                ("svg_sha256", sha256_hex(svg.as_bytes()).into()),
                ("svg", svg.into()),
            ])
        })
        .collect();
    Ok(analysis_evidence(
        report,
        "Geoscience data quality audit",
        "The audit checked available geochemical, statistical, spatial and provenance measures on their declared basis.",
        vec![citation(
            "methods",
            "Palikoi data quality methods",
            "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Data-Quality.md",
            Value::Null,
        )],
        figures,
    ))
}

fn analysis_evidence(
    analysis: Value,
    summary: &str,
    method: &str,
    references: Vec<Value>,
    figures: Vec<Value>,
) -> Value {
    Value::object([
        ("format", ANALYSIS_FORMAT.into()),
        (
            "generator",
            format!("Palikoi {}", env!("CARGO_PKG_VERSION")).into(),
        ),
        (
            "analysis_sha256",
            sha256_hex(analysis.encode().as_bytes()).into(),
        ),
        ("analysis", analysis),
        ("summary", summary.into()),
        ("method_description", method.into()),
        ("references", Value::Array(references)),
        ("figures", Value::Array(figures)),
    ])
}

pub(crate) fn save(path: &Path, evidence: &Value) -> Result<(), String> {
    crate::export::atomic_create(path, |file| writeln!(file, "{}", evidence.encode()))
        .map_err(|err| format!("Save {}: {err}", path.display()))
}
