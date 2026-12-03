use super::{migrate, transect_csv};
use crate::data::Body;
use crate::experiment::{Coordinate, field, label, locate};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::{Dataset, Extent, Kind, Pack, sha256_hex};
use crate::{mars_norm, metapelite, petrology};
use std::io::Write as _;
use std::path::Path;

const FORMAT: &str = "palikoi-paper-evidence/1";
const METHODS: &str = "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Methods.md";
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

pub(super) fn windows(site: Coordinate, angular: f64) -> Vec<Extent> {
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
    for pack in packs {
        for layer in &pack.layers {
            considered += 1;
            let mut points = Vec::new();
            let mut matched = 0;
            let mut anchor = Value::Null;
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
                }
            }
            if matched == 0 && anchor == Value::Null {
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
            ]));
        }
    }
    Ok(Value::object([
        ("body", body.name().into()),
        ("latitude", site.lat.into()),
        ("longitude", site.lon.into()),
        ("radius_km", radius_km.into()),
        ("reference_sphere_radius_m", radius.into()),
        ("layers_considered", (considered as f64).into()),
        ("layers", Value::Array(layers)),
    ]))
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
    let study_area = area(&project, installed, radius_km, &mut references)?;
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

pub(crate) fn save(path: &Path, evidence: &Value) -> Result<(), String> {
    crate::export::atomic_create(path, |file| writeln!(file, "{}", evidence.encode()))
        .map_err(|err| format!("Save {}: {err}", path.display()))
}
