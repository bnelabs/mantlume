use crate::figures;
use crate::references::{self, Reference, Run};
use crate::{Options, Result, array, number, study, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub(crate) const FORMAT: &str = "palikoi-manuscript/1";
const LEGACY_FORMAT: &str = "mantlume-manuscript/1";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Block {
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub key: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

impl Block {
    fn new(
        kind: &str,
        title: impl Into<String>,
        text: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.into(),
            title: title.into(),
            text: text.into(),
            key: key.into(),
            enabled: true,
        }
    }

    fn section(title: &str, prose: impl Into<String>) -> Self {
        Self::new("section", title, prose, "")
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Contributor {
    pub name: String,
    #[serde(default)]
    pub affiliations: Vec<String>,
    #[serde(default)]
    pub orcid: Option<String>,
    #[serde(default)]
    pub credit_roles: Vec<String>,
}

const CREDIT_ROLES: [&str; 14] = [
    "Conceptualization",
    "Data curation",
    "Formal analysis",
    "Funding acquisition",
    "Investigation",
    "Methodology",
    "Project administration",
    "Resources",
    "Software",
    "Supervision",
    "Validation",
    "Visualization",
    "Writing – original draft",
    "Writing – review & editing",
];

fn valid_orcid(value: &str) -> bool {
    let Some(value) = value.strip_prefix("https://orcid.org/") else {
        return false;
    };
    let bytes = value.as_bytes();
    if bytes.len() != 19 || [4, 9, 14].into_iter().any(|i| bytes[i] != b'-') {
        return false;
    }
    let Some(total) = bytes[..18]
        .iter()
        .enumerate()
        .filter(|(i, _)| ![4, 9, 14].contains(i))
        .try_fold(0_u32, |sum, (_, &digit)| {
            digit
                .is_ascii_digit()
                .then(|| 2 * (sum + u32::from(digit - b'0')))
        })
    else {
        return false;
    };
    let check = (12 - total % 11) % 11;
    bytes[18]
        == if check == 10 {
            b'X'
        } else {
            b'0' + check as u8
        }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Manuscript {
    pub format: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "references::Style::is_harvard")]
    pub citation_style: references::Style,
    #[serde(default)]
    pub study_area_sha256: Option<String>,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub affiliation: String,
    #[serde(default)]
    pub authors: Vec<Contributor>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub plain_language_summary: String,
    #[serde(default)]
    pub keywords: String,
    pub blocks: Vec<Block>,
    pub references: Vec<Reference>,
}

#[derive(Serialize)]
pub(crate) struct Template {
    pub manuscript: Manuscript,
    pub available_blocks: Vec<Block>,
}

fn cite(records: &[Reference], key: &str, locator: &str) -> String {
    if records.iter().any(|item| item.id == key) {
        if locator.is_empty() {
            format!(" [[{key}]]")
        } else {
            format!(" [[{key}|{locator}]]")
        }
    } else {
        String::new()
    }
}

fn clean_cell(value: &Value) -> String {
    match value {
        Value::String(s) => s.replace(['\t', '\n', '\r'], " "),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "—".into(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" / ")
            .replace(['\t', '\n', '\r'], " "),
        Value::Object(_) => "—".into(),
    }
}

fn consistency_blocks(audit: &Value) -> Vec<Block> {
    let result = audit.get("result").unwrap_or(audit);
    let status = result["overall_status"].as_str().unwrap_or("unknown");
    let agreements = result["verified_agreements"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let tensions = result["quantitative_tensions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let steps = result["ranked_falsifiable_next_steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut prose = format!(
        "The cross-disciplinary consistency audit status is {status}, evaluating {} verified agreement(s) and {} open quantitative tension(s).",
        agreements.len(),
        tensions.len(),
    );
    if !tensions.is_empty() {
        let ids: Vec<String> = tensions
            .iter()
            .filter_map(|t| {
                let id = t["id"].as_str()?;
                let z = t["abs_z_score"].as_f64()?;
                let sev = t["severity"].as_str().unwrap_or("open");
                Some(format!("{id} ({sev} tension, {z:.2} σ discrepancy)"))
            })
            .collect();
        if !ids.is_empty() {
            prose.push_str(" Unresolved cross-disciplinary discrepancies remain in tension: ");
            prose.push_str(&ids.join("; "));
            prose.push('.');
        }
    }

    let mut blocks = vec![Block::section(
        "Cross-Disciplinary Consistency & Open Tensions",
        prose,
    )];

    if !agreements.is_empty() {
        let mut rows = vec!["Check\tDomains\tObserved\tExpected\tUnit\t|z| (σ)".to_owned()];
        for row in agreements.iter().take(64) {
            rows.push(format!(
                "{}\t{}\t{}\t{}\t{}\t{:.2}",
                clean_cell(&row["id"]),
                clean_cell(&row["domains"]),
                clean_cell(&row["observed_value"]),
                clean_cell(&row["expected_value"]),
                clean_cell(&row["unit"]),
                row["abs_z_score"].as_f64().unwrap_or(0.0),
            ));
        }
        blocks.push(Block::new(
            "custom_table",
            "Cross-disciplinary verified agreements",
            rows.join("\n"),
            "",
        ));
    }

    if !tensions.is_empty() {
        let mut rows = vec![
            "Check\tDomains\tSeverity\tObserved\tExpected\tResidual\tUnit\t|z| (σ)".to_owned(),
        ];
        for row in tensions.iter().take(64) {
            rows.push(format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.2}",
                clean_cell(&row["id"]),
                clean_cell(&row["domains"]),
                clean_cell(&row["severity"]),
                clean_cell(&row["observed_value"]),
                clean_cell(&row["expected_value"]),
                clean_cell(&row["residual"]),
                clean_cell(&row["unit"]),
                row["abs_z_score"].as_f64().unwrap_or(0.0),
            ));
        }
        blocks.push(Block::new(
            "custom_table",
            "Cross-disciplinary quantitative tensions",
            rows.join("\n"),
            "",
        ));
    }

    if !steps.is_empty() {
        let mut rows = vec![
            "Rank\tTension\tPriority (σ)\tRecommended test\tPalikoi workflow\tFalsification criterion"
                .to_owned(),
        ];
        for row in steps.iter().take(64) {
            rows.push(format!(
                "{}\t{}\t{:.2}\t{}\t{}\t{}",
                clean_cell(&row["rank"]),
                clean_cell(&row["tension_id"]),
                row["priority_sigma"].as_f64().unwrap_or(0.0),
                clean_cell(&row["recommended_test"]),
                clean_cell(&row["palikoi_workflow"]),
                clean_cell(&row["falsification_criterion"]),
            ));
        }
        blocks.push(Block::new(
            "custom_table",
            "Ranked falsifiable next steps",
            rows.join("\n"),
            "",
        ));
    }

    blocks
}

pub(crate) fn template(evidence: &Value, options: &Options) -> Result<Template> {
    if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
        return analysis_template(evidence, options);
    }
    let project = &evidence["project"];
    let assay = &project["assay"]["record"]["attributes"]["assay"];
    let formation = &project["formation"];
    let layer = &formation["source"]["layer"];
    let result = &project["simulation"];
    let format = text(result, "/format")?;
    let body = text(project, "/setup/body")?;
    let sample = text(assay, "/sample_id")?;
    let unit = text(formation, "/name")?;
    let model = result["model"]
        .as_str()
        .or_else(|| result["algorithm"].as_str())
        .ok_or("Missing model version.")?;
    let findings = study::results(result, format)?;
    let references = references::from_evidence(evidence)?;
    let citation = |key: &str, locator: &str| cite(&references, key, locator);
    let assay_locator = match sample {
        "JFW-26" => "Appendix B, Table B.4",
        "15555" => "Table 1c",
        _ => "",
    };
    let map_locator = if body == "Mars" { "Figure 1B" } else { "" };
    let source_crs = text(layer, "/source_crs")?;
    let crs_name = source_crs
        .split_once("[\"")
        .and_then(|(_, value)| value.split_once('"').map(|(name, _)| name))
        .unwrap_or(source_crs);
    let mut context = format!(
        "{sample} is registered at {:.6}° latitude and {:.6}° east longitude on {body}. The survey identifies the location as {unit}, unit {}, source feature {}, at {}{}. The source survey uses {}.",
        number(project, "/assay/location/latitude")?,
        number(project, "/assay/location/longitude")?,
        text(formation, "/code")?,
        formation["feature_id"],
        text(layer, "/scale")?,
        citation("formation", map_locator),
        crs_name,
    );
    if let Some(value) = project
        .pointer("/terrain/elevation_m")
        .and_then(Value::as_f64)
    {
        context.push_str(&format!(
            "\n\nThe registered terrain cell is {value:.2} m relative to {}. The source grid is {}{}.",
            text(project, "/terrain/datum")?, text(project, "/terrain/source/layer/scale")?, citation("terrain", ""),
        ));
    }
    let area = &evidence["study_area"];
    let region = area["layers"].as_array();
    if let Some(layers) = region {
        let sources = layers
            .iter()
            .filter_map(|layer| layer["reference_id"].as_str())
            .collect::<BTreeSet<_>>();
        let citations = sources
            .into_iter()
            .map(|source| citation(source, ""))
            .collect::<String>();
        context.push_str(&format!(
            "\n\nThe installed atlas was queried at the sample and for point records within {} km on the body's reference sphere. {} of {} inspected layers returned a local match{citations}. The area supplement retains available published attributes and the source digests.",
            area["radius_km"], layers.len(), area["layers_considered"],
        ));
    }
    if let Some(history) = area.get("geological_history") {
        context.push_str(&format!(
            "\n\nThe age context uses nominal boundaries from the June 2026 International Chronostratigraphic Chart{}. Measured apparent ages, mapped age ranges and modeled events have separate evidence records{}.",
            citation("ics-history", ""), citation("formation", "") + &citation("methods", ""),
        ));
        if let Some(plate) = history["paleolatitude"]["present_plate_id"].as_u64() {
            context.push_str(&format!(
                " EarthByte assigns the modern coordinate to resolved plate {plate}. Its reconstructed latitude follows the available rotation chain for that plate{}.",
                citation("earthbyte-history", ""),
            ));
        }
    }
    let mut materials = format!(
        "The modeled bulk derives from the measured {sample} assay, analyzed by {}{}. The source reports the following uncertainty status: {}. The measurement table retains published units and excluded analytes separately.",
        text(assay, "/analysis_method")?,
        citation("assay", assay_locator) + &citation("apollo-chemistry", ""),
        text(assay, "/uncertainty/status")?.trim_end_matches('.'),
    );
    if let Some(iron) = assay
        .pointer("/measurements/iron_basis")
        .or_else(|| assay.get("iron_basis"))
        .and_then(Value::as_str)
    {
        materials.push_str(&format!(" The analytical iron basis is {iron}."));
    }
    if let Some(product) = assay["product_id"].as_str() {
        materials.push_str(&format!(" The instrument record is {product}."));
    }
    let mut method = format!(
        "{} The replay used {model}{}.",
        text(evidence, "/method_description")?,
        ["methods", "thermodynamics", "equilibrium"]
            .into_iter()
            .map(|id| citation(id, ""))
            .collect::<String>(),
    );
    for source in references
        .iter()
        .filter(|record| record.id.starts_with("method_source"))
    {
        let loc = if source.url.contains("02118-z") {
            "Table 4"
        } else if source.url.contains("1239463") {
            "Table 1"
        } else {
            ""
        };
        method.push_str(&format!(
            " A published methodological or comparison record accompanies the model{}.",
            citation(&source.id, loc)
        ));
    }
    let question = options.question.as_deref().unwrap_or("How do the measured composition and prescribed model conditions constrain the calculated response?");
    let introduction = format!(
        "{question} The study links a field or mission sample to an identifiable source map and a replayable calculation. The model isolates the response to the stated inputs. Independent observations provide the basis for evaluating its geological applicability{}.",
        citation("whetstone-field", ""),
    );
    let scope = study::model_scope(format);
    let mut blocks = vec![
        Block::section(
            "Abstract",
            format!(
                "Background\nThis study evaluates {sample} from {unit} on {body}.\n\nMethods\nThe replay uses {model} and the archived input assumptions.\n\nResults\n{findings}\n\nInterpretation\n{scope}"
            ),
        ),
        Block::section("Introduction", introduction),
        Block::section("Geological setting and study area", context),
    ];
    let tables = study::tables(evidence)?;
    let tabular = [
        (
            "region",
            "Local atlas evidence",
            "Point totals cover the specified radius. Mapped units and terrain are queried at the assay coordinate.",
        ),
        (
            "assay",
            "Analytical composition of the selected specimen",
            "A dash indicates that the source does not supply a value in that field. The uncertainty basis is preserved in the evidence.",
        ),
        (
            "parameters",
            "Model boundary conditions and numerical controls",
            "These values are model inputs and assumptions.",
        ),
        (
            "history",
            "Prescribed burial and exhumation",
            "Timing and depth refer to the modeled parcel.",
        ),
        (
            "path",
            "Prescribed pressure and temperature knots",
            "The full saved path is retained in the supplement.",
        ),
        (
            "overburden",
            "Overburden density by layer",
            "Depth is measured from the surface.",
        ),
        (
            "results",
            "Selected calculated states",
            "These are computed values. The supplement contains the full saved sequence.",
        ),
        (
            "hypothesis-comparison",
            "Competing models against reserved observations",
            "All models use the same validation observations. The supplement retains observation sources, individual residuals and the approved preview.",
        ),
        (
            "hypothesis-inference",
            "Bayesian fit and predictive diagnostics",
            "WAIC summarizes the observations used for fitting. Interpret differences alongside split R̂, effective sample size and the held-out predictive score.",
        ),
    ];
    let table_block = |key: &str| {
        tabular
            .iter()
            .find(|entry| entry.0 == key)
            .filter(|entry| tables.contains_key(entry.0))
            .map(|(key, title, description)| Block::new("table", *title, *description, *key))
    };
    blocks.extend(table_block("region"));
    blocks.push(Block::section("Materials and methods", materials));
    blocks.extend(table_block("assay"));
    blocks.push(Block::new("text", "Numerical method", method, ""));
    for key in ["parameters", "history", "path", "overburden"] {
        blocks.extend(table_block(key));
    }
    for (index, equation) in array(evidence, "/equations")?.iter().enumerate() {
        blocks.push(Block::new(
            "equation",
            text(equation, "/name")?,
            text(equation, "/basis")?,
            index.to_string(),
        ));
    }
    blocks.push(Block::section("Results", findings));
    blocks.extend(table_block("results"));
    blocks.extend(table_block("hypothesis-comparison"));
    blocks.extend(table_block("hypothesis-inference"));
    if !evidence["consistency_audit"].is_null() {
        blocks.extend(consistency_blocks(&evidence["consistency_audit"]));
    }
    for (index, (title, caption)) in figures::outline(evidence)?.into_iter().enumerate() {
        let is_assay = title == "Measured sample composition";
        blocks.push(Block::new(
            "figure",
            title,
            if is_assay {
                format!("{caption}{}", citation("assay", assay_locator))
            } else {
                caption
            },
            index.to_string(),
        ));
    }
    blocks.push(Block::section("Discussion and limitations", format!("{scope} The analytical record and mapped unit preserve the source conditions for this comparison. Extrapolation requires evidence from the target field area and pressure–temperature domain.")));
    blocks.push(Block::section("Conclusions", format!("The replay documents the response of {sample} to the stated model inputs. The results and numerical diagnostics can be reproduced from the archived inputs. Further tests can compare independent samples and alternative model histories under explicitly recorded conditions.")));
    blocks.push(Block::section("Data availability and reproducibility",
        format!("{} verified the archived calculation and its source packs. The supplement includes the original measurements, model assumptions, all saved outputs, available local atlas records, and file checksums. Tables and figures identify their units and data basis.", text(evidence, "/generator")?)));
    let available_blocks = blocks
        .iter()
        .filter(|block| matches!(block.kind.as_str(), "figure" | "table" | "equation"))
        .cloned()
        .collect();
    Ok(Template {
        manuscript: Manuscript {
            format: FORMAT.into(),
            project_sha256: text(evidence, "/pinned_project_canonical_sha256")?.into(),
            analysis_sha256: None,
            citation_style: options.citation_style.unwrap_or_default(),
            study_area_sha256: evidence["study_area_sha256"].as_str().map(str::to_owned),
            title: options.title.clone().unwrap_or_else(|| {
                project["setup"]["title"]
                    .as_str()
                    .unwrap_or("Palikoi study")
                    .to_owned()
            }),
            author: options.author.clone().unwrap_or_default(),
            affiliation: String::new(),
            authors: Vec::new(),
            highlights: vec![
                format!("The calculation uses the archived measurements of {sample}."),
                format!("The registered survey identifies its setting as {unit}."),
                format!("The bundle replays the calculation with {model}."),
            ],
            plain_language_summary: format!(
                "We used measurements from {sample} to calculate how the material responds to the conditions described in this study. The archived results show which findings come from measurements and which depend on the model inputs."
            ),
            keywords: format!("{body}, {unit}, {sample}"),
            blocks,
            references,
        },
        available_blocks,
    })
}

fn analysis_template(evidence: &Value, options: &Options) -> Result<Template> {
    let summary = text(evidence, "/summary")?;
    let format = text(evidence, "/analysis/format")?;
    let references = references::from_evidence(evidence)?;
    let method = text(evidence, "/method_description")?;
    let source_citations = references
        .iter()
        .filter(|entry| entry.id.starts_with("analysis-source"))
        .map(|entry| cite(&references, &entry.id, ""))
        .collect::<String>();
    let result = evidence
        .pointer("/analysis/result")
        .unwrap_or(&evidence["analysis"]);
    let iodp = format == "palikoi-basin-backstripping/1"
        && references.iter().any(|entry| entry.id == "m0027a-depth")
        && references.iter().any(|entry| {
            entry
                .url
                .eq_ignore_ascii_case("https://doi.org/10.1130/GES00857.1")
        });
    let title = if iodp {
        "Illustrative Miocene backstripping at IODP Hole M0027A".to_owned()
    } else if format == "palikoi-consistency-audit/1" {
        let status = result["overall_status"].as_str().unwrap_or("unknown");
        let n_agree = result["verified_agreements"].as_array().map_or(0, Vec::len);
        let n_tens = result["quantitative_tensions"]
            .as_array()
            .map_or(0, Vec::len);
        format!(
            "The cross-disciplinary consistency audit returned status {status} with {n_agree} verified agreement(s) and {n_tens} open quantitative tension(s)."
        )
    } else if format == "geochronology-weighted-mean/v1" {
        "Weighted mean of analytical ages".to_owned()
    } else {
        let title = summary
            .strip_prefix("run_")
            .unwrap_or(summary)
            .replace('_', " ");
        let mut chars = title.chars();
        chars.next().map_or(title.clone(), |first| {
            first.to_uppercase().to_string() + chars.as_str()
        })
    };
    let findings = if format == "palikoi-basin-backstripping/1" {
        let frames = array(result, "/frames")?;
        let values = frames
            .iter()
            .map(|frame| number(frame, "/airy_tectonic_subsidence_m"))
            .collect::<Result<Vec<_>>>()?;
        if values.is_empty() {
            return Err("The verified backstripping result has no reported frames.".into());
        }
        let low = values
            .iter()
            .copied()
            .min_by(f64::total_cmp)
            .unwrap_or_default();
        let high = values
            .iter()
            .copied()
            .max_by(f64::total_cmp)
            .unwrap_or_default();
        format!(
            "Calculated Airy tectonic subsidence spans {low:.1}–{high:.1} m across {} archived frames.",
            values.len()
        )
    } else if format == "palikoi-consistency-audit/1" {
        let status = result["overall_status"].as_str().unwrap_or("unknown");
        let n_agree = result["verified_agreements"].as_array().map_or(0, Vec::len);
        let n_tens = result["quantitative_tensions"]
            .as_array()
            .map_or(0, Vec::len);
        format!(
            "The cross-disciplinary consistency audit returned status {status} with {n_agree} verified agreement(s) and {n_tens} open quantitative tension(s)."
        )
    } else if format == "geochronology-weighted-mean/v1" {
        format!(
            "The included analyses give a weighted age of {:.2} ± {:.2} Ma at 2σ (expanded uncertainty). The MSWD is {:.2} across {} included measurements.",
            number(result, "/statistics/mean_age_ma")?,
            number(result, "/statistics/expanded_2sigma_ma")?,
            number(result, "/statistics/mswd")?,
            number(result, "/included_count")?
        )
    } else {
        "The archived records retain the numerical results, uncertainty fields and their measurement conventions.".into()
    };
    let mut blocks = vec![
        Block::section("Abstract", if iodp {
            "We backstrip an illustrative Miocene column at IODP Hole M0027A and report how the prescribed paleowater and sediment loads shape the Airy subsidence record.".to_string()
        } else if format == "palikoi-consistency-audit/1" {
            findings.clone()
        } else if format == "geochronology-weighted-mean/v1" {
            "We combine the archived analytical ages using their stated uncertainties and assess the dispersion of the included measurements.".to_string()
        } else {
            method.to_string()
        }),
        Block::section("Research question", options.question.as_deref().unwrap_or(if iodp {
            "How much Airy subsidence is implied by the prescribed shallow-shelf column and paleowater history?"
        } else {
            "What does the archived calculation show under its recorded inputs and assumptions?"
        })),
    ];
    if iodp {
        blocks.push(Block::section(
            "Geological setting and site",
            format!("IODP Hole M0027A was drilled on the New Jersey shallow continental shelf. The site has a sequence chronology from strontium isotope and biostratigraphic evidence{}. The archived seismic-to-core correlation provides an independent depth reference{}.",
                cite(&references, "analysis-source", "Table 2"), cite(&references, "m0027a-depth", "")),
        ));
    }
    let method_citation = cite(&references, "methods", "");
    if !evidence["geological_history"].is_null() {
        blocks.push(Block::section("Chronostratigraphic setting", format!(
            "The nominal geological time bands accompanying the analytical ages use the International Chronostratigraphic Chart, June 2026{}.",
            cite(&references, "ics-history", ""),
        )));
    }
    blocks.push(Block::section(
        "Materials and methods",
        format!(
            "{}{method_citation}{source_citations}.",
            method.trim_end_matches('.')
        ),
    ));
    let mut summary_table = vec!["Recorded quantity\tValue".to_owned()];
    fn scalars(value: &Value, prefix: &str, depth: usize, rows: &mut Vec<String>) {
        if let Some(fields) = value.as_object() {
            for (name, child) in fields {
                if rows.len() >= 25 {
                    break;
                }
                let name = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                if child.is_number() || child.is_boolean() {
                    rows.push(format!(
                        "{}\t{}",
                        name.replace(['\t', '\r', '\n'], " "),
                        child
                    ));
                } else if depth < 2 && child.is_object() {
                    scalars(child, &name, depth + 1, rows);
                }
            }
        }
    }
    scalars(result, "", 0, &mut summary_table);
    blocks.push(Block::section("Results", &findings));
    if format == "palikoi-basin-backstripping/1" {
        let mut table = vec![
            "Age (Ma)\tSediment thickness (m)\tAiry subsidence (m)\tSubsidence bracket from paleowater depth (m)".into(),
        ];
        for frame in array(result, "/frames")?.iter().take(64) {
            let bounds = &frame["paleowater_depth_bracket_m"];
            table.push(format!(
                "{:.2}\t{:.2}\t{:.2}\t{:.2} to {:.2}",
                number(frame, "/age_ma")?,
                number(frame, "/sediment_thickness_m")?,
                number(frame, "/airy_tectonic_subsidence_m")?,
                number(bounds, "/0")?,
                number(bounds, "/1")?
            ));
        }
        blocks.push(Block::new(
            "custom_table",
            "Backstripped intervals",
            table.join("\n"),
            "",
        ));
    }
    if summary_table.len() > 1 {
        blocks.push(Block::new(
            "custom_table",
            "Recorded numerical summary",
            summary_table.join("\n"),
            "",
        ));
    }
    if format == "palikoi-data-quality/1" {
        let mut table = vec!["Severity\tCheck\tAffected rows\tRecommended action".to_owned()];
        for row in result["findings"].as_array().into_iter().flatten().take(64) {
            let clean = |key: &str| {
                row[key]
                    .as_str()
                    .unwrap_or("")
                    .replace(['\t', '\n', '\r'], " ")
            };
            let count = row["affected_rows"].as_array().map_or(0, Vec::len);
            table.push(format!(
                "{}\t{}\t{count}\t{}",
                clean("severity"),
                clean("id"),
                clean("recommended_action")
            ));
        }
        if table.len() > 1 {
            blocks.push(Block::new(
                "custom_table",
                "Data quality findings",
                table.join("\n"),
                "",
            ));
        }
    }
    if let Some(disconfirming) = result["disconfirming_evidence"].as_array()
        && !disconfirming.is_empty()
    {
        let mut table = vec!["Reserved observation\tSource\tDisconfirming result".to_owned()];
        for row in disconfirming.iter().take(64) {
            let clean = |key| {
                row[key]
                    .as_str()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            table.push(
                [
                    clean("validation_id"),
                    clean("stream_source"),
                    clean("disconfirming_reason"),
                ]
                .join("\t"),
            );
        }
        blocks.push(Block::new(
            "custom_table",
            "Disconfirming evidence",
            table.join("\n"),
            "",
        ));
    }
    for (index, (title, caption)) in figures::outline(evidence)?.into_iter().enumerate() {
        blocks.push(Block::new("figure", title, caption, index.to_string()));
    }
    if format == "palikoi-consistency-audit/1" {
        blocks.extend(consistency_blocks(&evidence["analysis"]));
    } else if !evidence["consistency_audit"].is_null() {
        blocks.extend(consistency_blocks(&evidence["consistency_audit"]));
    }
    blocks.push(Block::section("Discussion", if iodp {
        "The backstripped history depends on the prescribed paleowater depth, assumed ages where direct control is absent, zero eustatic correction and the lumped shallow section. The model treats composite depth as approximate depth below seafloor."
    } else {
        "Interpret the numerical result within the sensitivity, calibration and observation scope recorded in the analysis."
    }));
    if let Some(trace) = result["traceability"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    {
        let mut table = vec!["Reserved record\tEvidence stream\tObservation SHA-256".to_owned()];
        for row in trace.iter().take(64) {
            let clean = |key: &str| {
                row[key]
                    .as_str()
                    .unwrap_or("")
                    .replace(['\t', '\n', '\r'], " ")
            };
            table.push(format!(
                "{}\t{}\t{}",
                clean("validation_id"),
                clean("evidence_stream"),
                clean("observation_sha256")
            ));
        }
        blocks.push(Block::section("Claim-to-evidence traceability", "The analysis supplement retains every reserved record, its original observations, both predictions and any disconfirming reason."));
        blocks.push(Block::new(
            "custom_table",
            "Reserved observation digests",
            table.join("\n"),
            "",
        ));
    }
    blocks.push(Block::section("Data availability and reproducibility",
        format!("{} verified the evidence supplied to this export. The supplement contains analysis.json and the SHA-256 inventory.", text(evidence, "/generator")?)));
    let available_blocks = blocks
        .iter()
        .filter(|block| matches!(block.kind.as_str(), "figure" | "custom_table"))
        .cloned()
        .collect();
    Ok(Template {
        manuscript: Manuscript {
            format: FORMAT.into(),
            project_sha256: String::new(),
            analysis_sha256: Some(text(evidence, "/analysis_sha256")?.into()),
            citation_style: options.citation_style.unwrap_or_default(),
            study_area_sha256: None,
            title: options.title.clone().unwrap_or(title),
            author: options.author.clone().unwrap_or_default(),
            affiliation: String::new(),
            authors: Vec::new(),
            highlights: Vec::new(),
            plain_language_summary: String::new(),
            keywords: String::new(),
            blocks,
            references,
        },
        available_blocks,
    })
}

impl Manuscript {
    pub(crate) fn validate(&self, evidence: &Value) -> Result<()> {
        let matches_digest = if evidence["format"].as_str() == Some(crate::ANALYSIS_FORMAT) {
            self.project_sha256.is_empty()
                && self.analysis_sha256.as_deref() == Some(text(evidence, "/analysis_sha256")?)
        } else {
            self.analysis_sha256.is_none()
                && self.project_sha256 == text(evidence, "/pinned_project_canonical_sha256")?
        };
        if !matches!(self.format.as_str(), FORMAT | LEGACY_FORMAT) || !matches_digest {
            return Err("This manuscript layout belongs to a different verified project.".into());
        }
        if self.study_area_sha256.as_deref() != evidence["study_area_sha256"].as_str() {
            return Err(
                "Open this layout with the study-area evidence from its original draft.".into(),
            );
        }
        if self.title.trim().is_empty()
            || self.title.len() > 400
            || self.blocks.len() > 250
            || self.references.len() > 500
            || !self.blocks.iter().any(|block| block.enabled)
        {
            return Err("Enter a title and include at least one block. A manuscript supports up to 250 blocks and 500 references.".into());
        }
        if self.authors.len() > 128
            || (!self.highlights.is_empty() && !(3..=5).contains(&self.highlights.len()))
            || self
                .highlights
                .iter()
                .any(|item| item.trim().is_empty() || item.len() > 320)
            || self.plain_language_summary.len() > 4_000
        {
            return Err("Use three to five concise highlights and up to 128 authors.".into());
        }
        let mut identifiers = BTreeSet::new();
        for author in &self.authors {
            if author.name.trim().is_empty()
                || author.name.len() > 256
                || author.affiliations.len() > 32
                || author
                    .affiliations
                    .iter()
                    .any(|item| item.trim().is_empty() || item.len() > 512)
                || author
                    .credit_roles
                    .iter()
                    .any(|role| !CREDIT_ROLES.contains(&role.as_str()))
                || author.credit_roles.iter().collect::<BTreeSet<_>>().len()
                    != author.credit_roles.len()
                || author
                    .orcid
                    .as_deref()
                    .is_some_and(|id| !valid_orcid(id) || !identifiers.insert(id))
            {
                return Err(format!(
                    "Check the author name, unique ORCID URI, affiliation and CRediT roles for {}.",
                    author.name
                )
                .into());
            }
        }
        for block in self.blocks.iter().filter(|b| b.enabled) {
            if !matches!(
                block.kind.as_str(),
                "section"
                    | "text"
                    | "figure"
                    | "table"
                    | "equation"
                    | "custom_equation"
                    | "custom_table"
                    | "link"
                    | "attachment"
            ) || block.text.len() > 40_000
                || block.title.len() > 600
                || block.key.len() > 4000
            {
                return Err(format!(
                    "Check the type or length of manuscript block {}.",
                    block.title
                )
                .into());
            }
        }
        Ok(())
    }
}

pub(crate) fn join(runs: &[Run]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}
