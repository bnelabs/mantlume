mod draft;
mod figures;
mod layout;
mod manuscript;
mod manuscript_edit;
mod pdf;
mod references;
mod study;
mod study_assistant;
mod verify_prose;
mod workbook;

use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const CRAFT_REVISION: &str = "58cc5b81edbfaaea017e72936f219cb3be603657";
const EVIDENCE_FORMAT: &str = "palikoi-paper-evidence/1";
const ANALYSIS_FORMAT: &str = "palikoi-analysis-evidence/1";
const LEGACY_EVIDENCE_FORMAT: &str = "mantlume-paper-evidence/1";
const LIMIT: u64 = 80_000_000;
const USAGE: &str = "palikoi-paper template EVIDENCE.json [--title TITLE] [--author AUTHORS] [--question TEXT]
palikoi-paper EVIDENCE.json NEW_FOLDER [--manuscript MANUSCRIPT.json] [--format docx|pdf|both] [--title TITLE] [--author AUTHORS] [--question TEXT] [--citation-style harvard|agu|gsa|nature|elsevier]
palikoi-paper verify-prose EVIDENCE.json DRAFT.txt
palikoi-paper verify-layout EVIDENCE.json MANUSCRIPT.json
palikoi-paper extract-workbook WORKBOOK.xlsx SHEET FIRST_ROW LAST_ROW
palikoi-paper preview-study ENDPOINT MODEL [--key-env ENV_NAME] < CONTEXT.json
palikoi-paper ask-study ENDPOINT MODEL [--key-env ENV_NAME] --approve SHA256 < CONTEXT.json
palikoi-paper preview-draft ENDPOINT MODEL PROMPT.txt
palikoi-paper ask-draft ENDPOINT MODEL PROMPT.txt EVIDENCE.json --approve SHA256
palikoi-paper edit-context EVIDENCE.json MANUSCRIPT.json
palikoi-paper preview-edit EVIDENCE.json MANUSCRIPT.json NEW_LAYOUT.json < ACTION.json
palikoi-paper apply-edit EVIDENCE.json MANUSCRIPT.json NEW_LAYOUT.json --approve SHA256 < ACTION.json";

#[derive(Clone, Copy, Default)]
enum Output {
    Docx,
    Pdf,
    #[default]
    Both,
}

impl Output {
    fn docx(self) -> bool {
        !matches!(self, Self::Pdf)
    }
    fn pdf(self) -> bool {
        !matches!(self, Self::Docx)
    }
}

#[derive(Default)]
struct Options {
    title: Option<String>,
    author: Option<String>,
    question: Option<String>,
    manuscript: Option<PathBuf>,
    output: Output,
    ai_endpoint: Option<String>,
    approve_ai: Option<String>,
    model: Option<String>,
    citation_style: Option<references::Style>,
}

struct Evidence<'a> {
    json: Value,
    primary_bytes: &'a str,
    primary_filename: &'static str,
}

impl<'a> Evidence<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self> {
        let json: Value = serde_json::from_slice(bytes)?;
        if text(&json, "/format")? == ANALYSIS_FORMAT {
            #[derive(Deserialize)]
            struct Analysis<'a> {
                #[serde(borrow)]
                analysis: &'a RawValue,
                #[serde(borrow, default)]
                geological_history: Option<&'a RawValue>,
                #[serde(borrow, default)]
                consistency_audit: Option<&'a RawValue>,
            }
            let input: Analysis = serde_json::from_slice(bytes)?;
            let primary_bytes = input.analysis.get();
            if text(&json, "/analysis_sha256")? != digest(primary_bytes.as_bytes()) {
                return Err("The analysis differs from its original evidence digest.".into());
            }
            text(&json, "/analysis/format")?;
            if let Some(history) = input.geological_history
                && text(&json, "/geological_history_sha256")? != digest(history.get().as_bytes())
            {
                return Err("The geological history differs from its evidence digest.".into());
            }
            if let Some(audit) = input.consistency_audit
                && text(&json, "/consistency_audit_sha256")? != digest(audit.get().as_bytes())
            {
                return Err("The consistency audit differs from its evidence digest.".into());
            }
            for figure in array(&json, "/figures")? {
                if text(figure, "/svg_sha256")? != digest(text(figure, "/svg")?.as_bytes()) {
                    return Err("A diagnostic SVG differs from its evidence digest.".into());
                }
            }
            return Ok(Self {
                json,
                primary_bytes,
                primary_filename: "analysis.json",
            });
        }
        #[derive(Deserialize)]
        struct Project<'a> {
            #[serde(borrow)]
            project: &'a RawValue,
            #[serde(borrow, default)]
            study_area: Option<&'a RawValue>,
            #[serde(borrow, default)]
            hypothesis_comparison: Option<&'a RawValue>,
            #[serde(borrow, default)]
            consistency_audit: Option<&'a RawValue>,
        }
        let project: Project = serde_json::from_slice(bytes)?;
        let project_bytes = project.project.get();
        if !matches!(
            text(&json, "/format")?,
            EVIDENCE_FORMAT | LEGACY_EVIDENCE_FORMAT
        ) || text(&json, "/project/format")? != "mantlume-project/2"
            || text(&json, "/pinned_project_canonical_sha256")? != digest(project_bytes.as_bytes())
            || !json["project"]["pack_pins"].is_array()
        {
            return Err(
                "Export verified, content-pinned evidence with palikoi project export-paper."
                    .into(),
            );
        }
        if let Some(area) = project.study_area
            && text(&json, "/study_area_sha256")? != digest(area.get().as_bytes())
        {
            return Err("The study-area evidence does not match its original digest.".into());
        }
        if let Some(comparison) = project.hypothesis_comparison
            && (text(&json, "/hypothesis_comparison/format")? != "palikoi-hypothesis-comparison/1"
                || text(&json, "/hypothesis_comparison_sha256")?
                    != digest(comparison.get().as_bytes()))
        {
            return Err("The hypothesis comparison differs from its evidence digest.".into());
        }
        if let Some(audit) = project.consistency_audit
            && text(&json, "/consistency_audit_sha256")? != digest(audit.get().as_bytes())
        {
            return Err("The consistency audit differs from its evidence digest.".into());
        }
        Ok(Self {
            json,
            primary_bytes: project_bytes,
            primary_filename: "project.json",
        })
    }
}

fn text<'a>(value: &'a Value, path: &str) -> Result<&'a str> {
    value
        .pointer(path)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Missing text at {path}.").into())
}

fn number(value: &Value, path: &str) -> Result<f64> {
    value
        .pointer(path)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("Missing finite number at {path}.").into())
}

fn array<'a>(value: &'a Value, path: &str) -> Result<&'a [Value]> {
    value
        .pointer(path)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Missing array at {path}.").into())
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(digest, "{byte:02x}");
    }
    digest
}

struct Bundle {
    path: PathBuf,
    files: BTreeMap<String, String>,
    complete: bool,
}

impl Bundle {
    fn new(path: PathBuf) -> Result<Self> {
        fs::create_dir(&path)?;
        Ok(Self {
            path,
            files: BTreeMap::new(),
            complete: false,
        })
    }

    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        craft_atomic::write_new(&self.path.join(name), bytes)?;
        self.files.insert(name.to_owned(), digest(bytes));
        Ok(())
    }

    fn finish(
        mut self,
        evidence: &Value,
        style: references::Style,
        ai: Option<Value>,
        prose: &Value,
    ) -> Result<()> {
        let manifest = json!({
            "format": "palikoi-paper-bundle/1",
            "exporter": format!("palikoi-paper {}", env!("CARGO_PKG_VERSION")),
            "craft_libs_revision": CRAFT_REVISION,
            "palikoi": evidence["generator"],
            "source_project_canonical_sha256": evidence["source_project_canonical_sha256"],
            "pinned_project_canonical_sha256": evidence["pinned_project_canonical_sha256"],
            "analysis_sha256": evidence["analysis_sha256"],
            "study_area_sha256": evidence["study_area_sha256"],
            "consistency_audit_sha256": evidence["consistency_audit_sha256"],
            "pack_pins": evidence["project"]["pack_pins"],
            "citation_style": style.name(),
            "ai_draft": ai,
            "prose_verification": {
                "report": "prose-verification.json",
                "status": prose["status"],
                "warning_count": prose["warnings"].as_array().map_or(0, Vec::len),
            },
            "files_sha256": self.files,
        });
        self.write("manifest.json", &serde_json::to_vec_pretty(&manifest)?)?;
        self.complete = true;
        println!("{}", self.path.display());
        Ok(())
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        if !self.complete {
            for name in self.files.keys() {
                let _ = fs::remove_file(self.path.join(name));
            }
            let _ = fs::remove_dir(&self.path);
        }
    }
}

fn options(arguments: &[OsString]) -> Result<Options> {
    let mut settings = Options::default();
    let (pairs, remainder) = arguments.as_chunks::<2>();
    let mut explicit_format = false;
    for pair in pairs {
        if pair[0] == "--manuscript" {
            if settings
                .manuscript
                .replace(PathBuf::from(&pair[1]))
                .is_some()
            {
                return Err("Each option may be specified once.".into());
            }
            continue;
        }
        if pair[0] == "--format" {
            if explicit_format {
                return Err("Each option may be specified once.".into());
            }
            explicit_format = true;
            settings.output = match pair[1].to_str() {
                Some("docx") => Output::Docx,
                Some("pdf") => Output::Pdf,
                Some("both") => Output::Both,
                _ => return Err("Choose docx, pdf or both.".into()),
            };
            continue;
        }
        if pair[0] == "--citation-style" {
            let input = pair[1].to_str().ok_or("Choose a citation style by name.")?;
            if settings
                .citation_style
                .replace(references::Style::read(input)?)
                .is_some()
            {
                return Err("Each option may be specified once.".into());
            }
            continue;
        }
        let slot = match pair[0].to_str() {
            Some("--title") => &mut settings.title,
            Some("--author") => &mut settings.author,
            Some("--question") => &mut settings.question,
            Some("--ai-endpoint") => &mut settings.ai_endpoint,
            Some("--approve-ai") => &mut settings.approve_ai,
            Some("--model") => &mut settings.model,
            _ => return Err(USAGE.into()),
        };
        let value = pair[1]
            .to_str()
            .map(str::trim)
            .filter(|value| {
                !value.is_empty() && value.len() <= 400 && !value.chars().any(char::is_control)
            })
            .ok_or("Supply 1–400 bytes of text for each option.")?;
        if slot.replace(value.to_string()).is_some() {
            return Err("Each option may be specified once.".into());
        }
    }
    if !remainder.is_empty() || settings.ai_endpoint.is_some() != settings.model.is_some() {
        return Err(USAGE.into());
    }
    if settings.ai_endpoint.is_some() != settings.approve_ai.is_some() {
        return Err("Use preview-draft to inspect the exact body and destination. For bundled drafts supply its digest with --approve-ai.".into());
    }
    Ok(settings)
}

fn evidence_bytes(input: &std::ffi::OsStr) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if input == "-" {
        io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    } else {
        File::open(input)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    }
    if bytes.len() as u64 > LIMIT {
        return Err("Choose a paper evidence file of at most 80 MB.".into());
    }
    Ok(bytes)
}

fn run() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h")) {
        println!("{USAGE}");
        return Ok(());
    }
    match args.as_slice() {
        [action, endpoint, model, prompt] if action == "preview-draft" => {
            println!(
                "{}",
                draft::preview(
                    endpoint.to_str().ok_or("Enter a loopback provider URL.")?,
                    model.to_str().ok_or("Enter a model ID.")?,
                    &draft_prompt(prompt)?,
                )?
            );
            return Ok(());
        }
        [action, endpoint, model, prompt, evidence, flag, approval]
            if action == "ask-draft" && flag == "--approve" =>
        {
            let preview = draft::preview(
                endpoint.to_str().ok_or("Enter a loopback provider URL.")?,
                model.to_str().ok_or("Enter a model ID.")?,
                &draft_prompt(prompt)?,
            )?;
            let evidence = evidence_bytes(evidence)?;
            let evidence = Evidence::read(&evidence)?;
            let reply = draft::complete(
                &preview,
                approval
                    .to_str()
                    .ok_or("Use the reviewed drafting SHA-256.")?,
            )?;
            println!(
                "{}",
                json!({
                    "format":"palikoi-manuscript-advice/1",
                    "prompt_sha256":preview["prompt_sha256"],
                    "request_sha256":preview["approval_sha256"],
                    "reply_sha256":digest(reply.as_bytes()),
                    "draft":reply,
                    "prose_verification":verify_prose::verify(&evidence.json, &reply)?,
                })
            );
            return Ok(());
        }
        [action, evidence, layout] if action == "edit-context" || action == "verify-layout" => {
            let reader = if action == "edit-context" {
                manuscript_edit::context
            } else {
                manuscript_edit::audit
            };
            println!("{}", reader(Path::new(evidence), Path::new(layout))?);
            return Ok(());
        }
        [action, evidence, layout, output] if action == "preview-edit" => {
            return manuscript_edit::run(
                Path::new(evidence),
                Path::new(layout),
                Path::new(output),
                None,
            );
        }
        [action, evidence, layout, output, flag, approval]
            if action == "apply-edit" && flag == "--approve" =>
        {
            let approval = approval.to_str().ok_or("Use the reviewed edit SHA-256.")?;
            return manuscript_edit::run(
                Path::new(evidence),
                Path::new(layout),
                Path::new(output),
                Some(approval),
            );
        }
        _ => {}
    }
    if let [action, endpoint, model, settings @ ..] = args.as_slice()
        && matches!(action.to_str(), Some("ask-study" | "preview-study"))
    {
        if settings.len() % 2 != 0 {
            return Err(USAGE.into());
        }
        let mut key_env = None;
        let mut approve = None;
        for [flag, value] in settings.as_chunks::<2>().0 {
            let slot = match flag.to_str() {
                Some("--key-env") => &mut key_env,
                Some("--approve") if action == "ask-study" => &mut approve,
                _ => return Err(USAGE.into()),
            };
            if slot.is_some() {
                return Err("Specify each assistant flag once.".into());
            }
            *slot = Some(value.to_str().ok_or("Use Unicode assistant settings.")?);
        }
        return study_assistant::run(
            endpoint.to_str().ok_or("Enter a provider URL.")?,
            model.to_str().ok_or("Enter a model ID.")?,
            key_env,
            approve,
            action == "preview-study",
        );
    }
    if args
        .first()
        .is_some_and(|action| action == "extract-workbook")
    {
        let [_, path, sheet, first, last] = args.as_slice() else {
            return Err(USAGE.into());
        };
        let sheet = sheet.to_str().ok_or("Expected a Unicode sheet name.")?;
        let first = first
            .to_str()
            .ok_or("Expected a first row number.")?
            .parse()?;
        let last = last
            .to_str()
            .ok_or("Expected a last row number.")?
            .parse()?;
        let table = workbook::extract(Path::new(path), sheet, first, last)?;
        let mut out = io::stdout().lock();
        serde_json::to_writer(&mut out, &table)?;
        writeln!(out)?;
        return Ok(());
    }
    if let [action, input, args @ ..] = args.as_slice()
        && action == "template"
    {
        let options = options(args)?;
        let bytes = evidence_bytes(input)?;
        let evidence = Evidence::read(&bytes)?;
        let template = layout::template(&evidence.json, &options)?;
        println!("{}", serde_json::to_string_pretty(&template)?);
        return Ok(());
    }
    if let [action, input, draft] = args.as_slice()
        && action == "verify-prose"
    {
        let bytes = evidence_bytes(input)?;
        let evidence = Evidence::read(&bytes)?;
        let mut text = String::new();
        File::open(draft)?.take(400_001).read_to_string(&mut text)?;
        if text.len() > 400_000 {
            return Err("Choose a prose file of at most 400 kB.".into());
        }
        let report = verify_prose::verify(&evidence.json, &text)?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    let [input, destination, args @ ..] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let options = options(args)?;
    if let Some(endpoint) = &options.ai_endpoint {
        draft::loopback(endpoint)?;
    }
    let bytes = evidence_bytes(input)?;
    let evidence = Evidence::read(&bytes)?;
    let mut directory = std::env::current_dir()?;
    let mut layout = if let Some(path) = &options.manuscript {
        let path = fs::canonicalize(path)?;
        directory = path
            .parent()
            .ok_or("The manuscript layout needs a directory.")?
            .to_owned();
        let mut bytes = Vec::new();
        File::open(path)?.take(8_000_001).read_to_end(&mut bytes)?;
        if bytes.len() > 8_000_000 {
            return Err("Choose a manuscript layout of at most 8 MB.".into());
        }
        serde_json::from_slice::<layout::Manuscript>(&bytes)?
    } else {
        layout::template(&evidence.json, &options)?.manuscript
    };
    layout.validate(&evidence.json)?;
    if let Some(style) = options.citation_style {
        layout.citation_style = style;
    }
    layout.format = layout::FORMAT.into();
    let mut bundle = Bundle::new(Path::new(destination).to_owned())?;
    bundle.write("evidence.json", &bytes)?;
    let mut primary = evidence.primary_bytes.as_bytes().to_vec();
    primary.write_all(b"\n")?;
    bundle.write(evidence.primary_filename, &primary)?;
    if !evidence.json["study_area"].is_null() {
        bundle.write(
            "study-area.json",
            &serde_json::to_vec_pretty(&evidence.json["study_area"])?,
        )?;
    }
    for (key, name) in [
        ("trajectory", "trajectory.csv"),
        ("phases", "phases.csv"),
        ("components", "components.csv"),
    ] {
        if let Some(csv) = evidence.json["tables"][key].as_str() {
            bundle.write(name, csv.as_bytes())?;
        }
    }
    let graphics = figures::export(&evidence.json, &mut bundle)?;
    let author_copy = manuscript::write(
        &evidence.json,
        &mut layout,
        &directory,
        &graphics,
        options.output,
        &mut bundle,
    )?;
    let prose = verify_prose::manuscript(&evidence.json, &layout)?;
    bundle.write(
        "prose-verification.json",
        &serde_json::to_vec_pretty(&prose)?,
    )?;
    let prompt = draft::prompt(&author_copy);
    bundle.write("ai-prompt.txt", prompt.as_bytes())?;
    let ai = if let (Some(endpoint), Some(model), Some(approval)) =
        (&options.ai_endpoint, &options.model, &options.approve_ai)
    {
        let preview = draft::preview(endpoint, model, &prompt)?;
        if preview["approval_sha256"] != approval.as_str() {
            return Err(
                "The drafting bytes changed. Review the current prompt before sending.".into(),
            );
        }
        let mut record = json!({"endpoint": endpoint, "model": model,
                                "prompt_sha256": preview["prompt_sha256"],
                                "request_sha256": preview["approval_sha256"]});
        match draft::complete(&preview, approval) {
            Ok(draft) => {
                record["reply_sha256"] = digest(draft.as_bytes()).into();
                bundle.write("ai-draft.txt", draft.as_bytes())?;
                let verification = verify_prose::verify(&evidence.json, &draft)?;
                bundle.write(
                    "ai-draft-verification.json",
                    &serde_json::to_vec_pretty(&verification)?,
                )?;
                record["status"] = "author_review_required".into();
            }
            Err(error) => {
                eprintln!("Local drafting did not complete: {error}");
                record["status"] = "failed".into();
                record["error"] = error.to_string().into();
            }
        }
        Some(record)
    } else {
        None
    };
    bundle.finish(&evidence.json, layout.citation_style, ai, &prose)
}

fn draft_prompt(path: &OsString) -> Result<String> {
    let mut prompt = String::new();
    File::open(path)?.take(48_001).read_to_string(&mut prompt)?;
    if prompt.len() > 48_000 {
        return Err("Use a drafting prompt of at most 48 KB.".into());
    }
    Ok(prompt)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Palikoi Paper: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_evidence_labels_require_the_original_project_digest() {
        let project = r#"{"format":"mantlume-project/2","pack_pins":[]}"#;
        let hash = digest(project.as_bytes());
        for format in [EVIDENCE_FORMAT, LEGACY_EVIDENCE_FORMAT] {
            let evidence = format!(
                r#"{{"format":"{format}","project":{project},"pinned_project_canonical_sha256":"{hash}"}}"#
            );
            assert!(Evidence::read(evidence.as_bytes()).is_ok());
            let edited = evidence.replace(r#""pack_pins":[]"#, r#""pack_pins":[{}]"#);
            assert!(Evidence::read(edited.as_bytes()).is_err());
        }
    }
}
