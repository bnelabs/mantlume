//! Resource URI templates and user-selectable workflows.

use super::Atlas;
use crate::{
    experiment::{field, fields, label},
    json::Value,
};

const PROMPTS: &[(&str, &str, &str)] = &[
    (
        "ingest-and-audit-dataset",
        "Ingest and audit a geoscience dataset",
        "Use sniff_data_file to discover columns and row conventions. Present a mapping and its uncertainty or censoring decisions, then run preview_ingest_mapping. With the user's chosen destination, create the pack and call audit_data_quality. Report source pins, warnings and blockers before using the rows in a model.",
    ),
    (
        "diagnose-model-discrepancy",
        "Diagnose an observed model discrepancy",
        "Open the pinned Study and identify the measured quantities, reported analytical uncertainties and model assumptions. Compare proposed interventions with run_sobol_sensitivity and a digest-approved competing hypothesis suite. Score against reserved validation records and retain discrepancies and missing predictions when reporting the outcome.",
    ),
    (
        "build-geological-cross-section",
        "Build a source-pinned geological cross-section",
        "Check the terrain datum and selected survey and borehole layers. Build a geological section using an explicit transect and cite the pinned layers. Use independently specified structural projections, conductivity and density contrasts. Compare gravity and thermal calculations with available observations and report coverage gaps.",
    ),
    (
        "prepare-journal-manuscript",
        "Prepare an evidence-backed manuscript",
        "Replay the saved project or analysis receipt. Compile the source citations, region context, figure data and numerical uncertainty. Attach a claim audit and all disconfirming records when present. Use measured and simulated values according to their recorded roles. Ask the author to review the editable manuscript and any additional factual claims.",
    ),
];

pub(super) fn prompts() -> Value {
    Value::object([(
        "prompts",
        Value::Array(
            PROMPTS
                .iter()
                .map(|&(name, title, _)| {
                    Value::object([
                        ("name", name.into()),
                        ("description", title.into()),
                        (
                            "arguments",
                            Value::Array(vec![Value::object([
                                ("name", "target".into()),
                                (
                                    "description",
                                    "Local dataset, project or study scope".into(),
                                ),
                                ("required", Value::Bool(false)),
                            ])]),
                        ),
                    ])
                })
                .collect(),
        ),
    )])
}

pub(super) fn prompt(params: &Value) -> Result<Value, String> {
    let name = label(params, "name")?;
    let (_, title, instructions) = PROMPTS
        .iter()
        .find(|(entry, _, _)| *entry == name)
        .ok_or_else(|| format!("Unknown prompt {name}."))?;
    let mut prompt = instructions.to_string();
    if let Some(arguments) = params.get("arguments") {
        fields(arguments, "prompt arguments", &["target"])?;
        if arguments.get("target").is_some() {
            let target = label(arguments, "target")?;
            prompt.push_str("\n\nRequested target\n");
            prompt.push_str(&Value::from(target).encode());
        }
    }
    Ok(Value::object([
        ("description", (*title).into()),
        (
            "messages",
            Value::Array(vec![Value::object([
                ("role", "user".into()),
                (
                    "content",
                    Value::object([("type", "text".into()), ("text", prompt.into())]),
                ),
            ])]),
        ),
    ]))
}

pub(super) fn templates() -> Value {
    let paths = [
        (
            "palikoi://packs/{pack_id}/{version}",
            "Registered atlas pack edition",
        ),
        (
            "palikoi://features/{pack_id}/{layer}/{feature_id}",
            "Atlas feature from a uniquely registered pack",
        ),
        ("palikoi://examples/{name}", "Bundled example input"),
    ];
    Value::object([(
        "resourceTemplates",
        Value::Array(
            paths
                .into_iter()
                .map(|(uri, name)| {
                    Value::object([
                        ("uriTemplate", uri.into()),
                        ("name", name.into()),
                        ("mimeType", "application/json".into()),
                    ])
                })
                .collect(),
        ),
    )])
}

fn decoded(segment: &str) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut input = segment.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hex = |byte: Option<u8>| {
                byte.and_then(|b| (b as char).to_digit(16))
                    .ok_or("Invalid URI escape.")
            };
            bytes.push((16 * hex(input.next())? + hex(input.next())?) as u8);
        } else {
            bytes.push(byte);
        }
    }
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    if text.is_empty()
        || text
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\' | '?' | '#'))
    {
        return Err("Invalid Palikoi resource path segment.".into());
    }
    Ok(text)
}

pub(super) fn resource(atlas: &mut Atlas, uri: &str) -> Result<Value, String> {
    let pieces: Vec<_> = uri
        .strip_prefix("palikoi://")
        .ok_or("Unknown resource URI.")?
        .split('/')
        .collect();
    match pieces.as_slice() {
        ["packs", pack_id, version] => {
            let pack_id = decoded(pack_id)?;
            let version = decoded(version)?;
            let args = Value::object([("pack_id", pack_id.into()), ("version", version.into())]);
            atlas.requested_pack(&args, "atlas resource")?.metadata()
        }
        ["features", pack_id, layer, id] => {
            let pack_id = decoded(pack_id)?;
            let mut candidates = atlas.load()?.iter().filter(|pack| pack.id == pack_id);
            let pack = candidates
                .next()
                .ok_or("Register the requested atlas pack.")?;
            if candidates.next().is_some() {
                return Err("The pack has multiple editions. Read the feature with an explicit version using the atlas tool.".into());
            }
            let id = decoded(id)?
                .parse::<u32>()
                .map_err(|error| error.to_string())?;
            pack.feature(&decoded(layer)?, id)
        }
        ["examples", name] => {
            let uri = format!("palikoi://examples/{}", decoded(name)?);
            let (_, _, example) = super::EXAMPLES
                .iter()
                .find(|(address, _, _)| *address == uri)
                .ok_or("Unknown bundled example.")?;
            crate::json::parse(example)
        }
        _ => Err("Resource not found.".into()),
    }
}

pub(super) fn progress_token(request: &Value) -> Option<Value> {
    if request.get("jsonrpc")?.text()? != "2.0" || request.get("method")?.text()? != "tools/call" {
        return None;
    }
    request.get("id")?;
    let params = request.get("params")?;
    let name = field(params, "name").ok()?.text()?;
    if !matches!(
        name,
        "run_sobol_sensitivity"
            | "run_bayesian_inversion"
            | "sample_phase_diagram"
            | "run_reactive_transport_1d"
            | "run_barrier_kriging"
            | "audit_scientific_claim"
    ) || params
        .get("arguments")
        .is_some_and(|args| !matches!(args, Value::Object(_)))
    {
        return None;
    }
    let token = params.get("_meta")?.get("progressToken")?;
    (token.text().is_some() || token.i64().is_some() || token.exact_integer().is_some())
        .then(|| token.clone())
}

pub(super) fn progress(token: &Value, stage: f64, message: &str) -> Value {
    Value::object([
        ("jsonrpc", "2.0".into()),
        ("method", "notifications/progress".into()),
        (
            "params",
            Value::object([
                ("progressToken", token.clone()),
                ("progress", stage.into()),
                ("total", 2.0.into()),
                ("message", message.into()),
            ]),
        ),
    ])
}
