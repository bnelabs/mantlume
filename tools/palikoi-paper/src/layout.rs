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
pub(crate) struct Manuscript {
    pub format: String,
    pub project_sha256: String,
    #[serde(default)]
    pub study_area_sha256: Option<String>,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub affiliation: String,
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

pub(crate) fn template(evidence: &Value, options: &Options) -> Result<Template> {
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
    let mut materials = format!(
        "The modeled bulk derives from the measured {sample} assay, analyzed by {}{}. The source reports the following uncertainty status: {}. The measurement table retains published units and excluded analytes separately.",
        text(assay, "/analysis_method")?,
        citation("assay", assay_locator) + &citation("apollo-chemistry", ""),
        text(assay, "/uncertainty/status")?,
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
                "This study evaluates {sample} from {unit} on {body} using a reproducible {model} calculation. {findings} {scope}"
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
            study_area_sha256: evidence["study_area_sha256"].as_str().map(str::to_owned),
            title: options.title.clone().unwrap_or_else(|| {
                project["setup"]["title"]
                    .as_str()
                    .unwrap_or("Palikoi study")
                    .to_owned()
            }),
            author: options.author.clone().unwrap_or_default(),
            affiliation: String::new(),
            keywords: format!("{body}, {unit}, {sample}"),
            blocks,
            references,
        },
        available_blocks,
    })
}

impl Manuscript {
    pub(crate) fn validate(&self, evidence: &Value) -> Result<()> {
        if !matches!(self.format.as_str(), FORMAT | LEGACY_FORMAT)
            || self.project_sha256 != text(evidence, "/pinned_project_canonical_sha256")?
        {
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
