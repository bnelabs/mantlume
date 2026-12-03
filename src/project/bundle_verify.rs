//! Cold-host offline digest and replay verifier for Palikoi receipts, evidence, and paper bundles.

use crate::experiment;
use crate::json::Value;
use crate::packs::{Pack, sha256_hex};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path};

pub(crate) const FORMAT: &str = "palikoi-bundle-verification/1";
const MAX_JSON_BYTES: u64 = 80_000_000;

struct AuditState {
    files_checked: usize,
    digests_verified: usize,
    replays_verified: usize,
    failures: Vec<Value>,
    checked_receipts: BTreeSet<String>,
}

impl AuditState {
    fn new() -> Self {
        Self {
            files_checked: 0,
            digests_verified: 0,
            replays_verified: 0,
            failures: Vec::new(),
            checked_receipts: BTreeSet::new(),
        }
    }

    fn fail(&mut self, check: &str, detail: impl Into<String>) {
        self.failures.push(Value::object([
            ("check", check.into()),
            ("detail", Value::from(detail.into())),
        ]));
    }

    fn check_digest(&mut self, label: &str, bytes: &[u8], expected: &str) {
        let actual = sha256_hex(bytes);
        if actual == expected {
            self.digests_verified += 1;
        } else {
            self.fail(
                label,
                format!("SHA-256 mismatch: expected {expected}, computed {actual}."),
            );
        }
    }

    fn verify_json_document(&mut self, doc: &Value, label: &str, installed: &[&Pack]) {
        let fmt = doc.get("format").and_then(Value::text).unwrap_or("");
        match fmt {
            "palikoi-analysis-evidence/1" => {
                if let (Some(expected), Some(analysis)) = (
                    doc.get("analysis_sha256").and_then(Value::text),
                    doc.get("analysis"),
                ) {
                    self.check_digest(
                        &format!("{label}:analysis_sha256"),
                        analysis.encode().as_bytes(),
                        expected,
                    );
                } else {
                    self.fail(
                        &format!("{label}:analysis_sha256"),
                        "Missing analysis or analysis_sha256 in evidence document.",
                    );
                }
                for (hash_key, data_key) in [
                    ("geological_history_sha256", "geological_history"),
                    ("consistency_audit_sha256", "consistency_audit"),
                ] {
                    if let (Some(expected), Some(val)) =
                        (doc.get(hash_key).and_then(Value::text), doc.get(data_key))
                    {
                        self.check_digest(
                            &format!("{label}:{hash_key}"),
                            val.encode().as_bytes(),
                            expected,
                        );
                    }
                }
                if let Some(Value::Array(figs)) = doc.get("figures") {
                    for (idx, fig) in figs.iter().enumerate() {
                        if let (Some(expected), Some(svg)) = (
                            fig.get("svg_sha256").and_then(Value::text),
                            fig.get("svg").and_then(Value::text),
                        ) {
                            self.check_digest(
                                &format!("{label}:figures[{idx}].svg_sha256"),
                                svg.as_bytes(),
                                expected,
                            );
                        }
                    }
                }
                if let Some(analysis) = doc.get("analysis") {
                    self.verify_receipt(analysis, &format!("{label}:analysis"), installed);
                }
                if let Some(audit) = doc.get("consistency_audit") {
                    self.verify_receipt(audit, &format!("{label}:consistency_audit"), installed);
                }
            }
            "palikoi-paper-evidence/1" | "mantlume-paper-evidence/1" => {
                if let (Some(expected), Some(proj)) = (
                    doc.get("pinned_project_canonical_sha256")
                        .and_then(Value::text),
                    doc.get("project"),
                ) {
                    self.check_digest(
                        &format!("{label}:pinned_project_canonical_sha256"),
                        proj.encode().as_bytes(),
                        expected,
                    );
                } else {
                    self.fail(
                        &format!("{label}:pinned_project_canonical_sha256"),
                        "Missing project or pinned_project_canonical_sha256.",
                    );
                }
                for (hash_key, data_key) in [
                    ("study_area_sha256", "study_area"),
                    ("hypothesis_comparison_sha256", "hypothesis_comparison"),
                    ("consistency_audit_sha256", "consistency_audit"),
                ] {
                    if let (Some(expected), Some(val)) =
                        (doc.get(hash_key).and_then(Value::text), doc.get(data_key))
                    {
                        self.check_digest(
                            &format!("{label}:{hash_key}"),
                            val.encode().as_bytes(),
                            expected,
                        );
                    }
                }
            }
            _ => {
                self.verify_receipt(doc, label, installed);
            }
        }
    }

    fn verify_receipt(&mut self, doc: &Value, label: &str, installed: &[&Pack]) {
        if let (Some(req), Some(expected)) = (
            doc.get("request"),
            doc.get("request_sha256").and_then(Value::text),
        ) {
            self.check_digest(
                &format!("{label}:request_sha256"),
                req.encode().as_bytes(),
                expected,
            );
        }
        let Some(fmt) = doc.get("format").and_then(Value::text) else {
            return;
        };
        let Some(needs_packs) = crate::research::saved_needs_packs(doc) else {
            return;
        };
        if needs_packs && installed.is_empty() {
            self.fail(
                &format!("{label}:replay({fmt})"),
                "Pack-bound receipt requires matching installed atlas packs for full replay.",
            );
            return;
        }
        let fingerprint = format!("{label}:{fmt}");
        if !self.checked_receipts.insert(fingerprint) {
            return;
        }
        match crate::research::replay(doc, installed) {
            Ok(Some(_)) => {
                self.replays_verified += 1;
            }
            Ok(None) => {}
            Err(err) => {
                self.fail(&format!("{label}:replay({fmt})"), err);
            }
        }
    }
}

fn is_safe_relative(rel: &str) -> bool {
    let path = Path::new(rel);
    !rel.contains('\\')
        && !path.as_os_str().is_empty()
        && path
            .components()
            .all(|comp| matches!(comp, Component::Normal(_)))
}

fn verify_directory(dir: &Path, installed: &[&Pack], state: &mut AuditState) {
    let manifest_path = dir.join("manifest.json");
    if manifest_path.is_file() {
        match experiment::read_json(&manifest_path, MAX_JSON_BYTES, "bundle manifest") {
            Ok(manifest) => {
                state.files_checked += 1;
                if let Some(Value::Object(files_map)) = manifest.get("files_sha256") {
                    for (name, expected_val) in files_map {
                        if !is_safe_relative(name) {
                            state.fail(
                                "manifest:path",
                                format!("Unsafe relative file entry in manifest: {name}"),
                            );
                            continue;
                        }
                        let Some(expected) = expected_val.text() else {
                            state.fail(
                                &format!("manifest:{name}"),
                                "Expected hex SHA-256 string in files_sha256.",
                            );
                            continue;
                        };
                        let file_path = dir.join(name);
                        match fs::read(&file_path) {
                            Ok(bytes) => {
                                state.files_checked += 1;
                                state.check_digest(
                                    &format!("files_sha256:{name}"),
                                    &bytes,
                                    expected,
                                );
                            }
                            Err(err) => {
                                state.fail(
                                    &format!("files_sha256:{name}"),
                                    format!("Missing or unreadable file {name}: {err}"),
                                );
                            }
                        }
                    }
                } else if manifest.get("layers").is_some() {
                    match Pack::open(dir).and_then(|pack| pack.verify()) {
                        Ok(_) => {
                            state.replays_verified += 1;
                        }
                        Err(err) => {
                            state.fail("pack:verify", err);
                        }
                    }
                }
            }
            Err(err) => state.fail("manifest.json", err),
        }
    }

    let mut json_names = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                && let Some(name) = p.file_name().and_then(|n| n.to_str())
                && name != "manifest.json"
            {
                json_names.push(name.to_owned());
            }
        }
    }
    json_names.sort();

    for name in json_names {
        let p = dir.join(&name);
        match experiment::read_json(&p, MAX_JSON_BYTES, "bundle document") {
            Ok(doc) => {
                state.files_checked += 1;
                state.verify_json_document(&doc, &name, installed);
            }
            Err(err) => state.fail(&name, err),
        }
    }

    if state.files_checked == 0 {
        state.fail(
            "bundle",
            format!(
                "No verifiable manifest or JSON receipts found in {}.",
                dir.display()
            ),
        );
    }
}

pub(crate) fn verify(target: &Path, installed: &[&Pack]) -> Result<Value, String> {
    if !target.exists() {
        return Err(format!(
            "Verification target does not exist: {}",
            target.display()
        ));
    }
    let mut state = AuditState::new();
    if target.is_dir() {
        verify_directory(target, installed, &mut state);
    } else if target.is_file() {
        let doc = experiment::read_json(target, MAX_JSON_BYTES, "verification document")?;
        state.files_checked += 1;
        let label = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("target.json");
        state.verify_json_document(&doc, label, installed);
        if state.digests_verified == 0 && state.replays_verified == 0 && state.failures.is_empty() {
            state.fail(
                label,
                "Document did not match a pinned Palikoi receipt, evidence bundle, or manifest format.",
            );
        }
    } else {
        return Err(format!("Unsupported bundle path: {}", target.display()));
    }

    let status = if state.failures.is_empty() {
        "verified"
    } else {
        "failed"
    };
    let summary = Value::object([
        ("format", FORMAT.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("status", status.into()),
        ("target", target.display().to_string().into()),
        ("files_checked", (state.files_checked as f64).into()),
        ("digests_verified", (state.digests_verified as f64).into()),
        ("replays_verified", (state.replays_verified as f64).into()),
        ("failures", Value::Array(state.failures)),
    ]);
    let report_sha256 = sha256_hex(summary.encode().as_bytes());
    let mut fields = match summary {
        Value::Object(map) => map,
        _ => return Err("Internal summary serialization error.".into()),
    };
    fields.insert("report_sha256".into(), report_sha256.into());
    Ok(Value::Object(fields))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    use crate::research::consistency;
    use std::io::Write as _;

    #[test]
    fn verifies_valid_receipt_evidence_and_paper_bundle_then_catches_tampering() {
        let req = parse(
            r#"{
                "source": "Bundle test",
                "qa_report": {"summary": {"blockers": 0}}
            }"#,
        )
        .unwrap();
        let receipt = consistency::run(&req).unwrap();
        let dir = std::env::temp_dir().join(format!("palikoi-bundle-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let receipt_bytes = format!("{}\n", receipt.encode());
        let receipt_sha = sha256_hex(receipt_bytes.as_bytes());
        fs::File::create(dir.join("analysis.json"))
            .unwrap()
            .write_all(receipt_bytes.as_bytes())
            .unwrap();

        let evidence = Value::object([
            ("format", "palikoi-analysis-evidence/1".into()),
            (
                "analysis_sha256",
                sha256_hex(receipt.encode().as_bytes()).into(),
            ),
            ("analysis", receipt.clone()),
        ]);
        let ev_bytes = format!("{}\n", evidence.encode());
        let ev_sha = sha256_hex(ev_bytes.as_bytes());
        fs::File::create(dir.join("evidence.json"))
            .unwrap()
            .write_all(ev_bytes.as_bytes())
            .unwrap();

        let manifest = Value::object([
            ("format", "palikoi-paper-bundle/1".into()),
            (
                "files_sha256",
                Value::object([
                    ("analysis.json", receipt_sha.into()),
                    ("evidence.json", ev_sha.into()),
                ]),
            ),
        ]);
        fs::File::create(dir.join("manifest.json"))
            .unwrap()
            .write_all(manifest.encode().as_bytes())
            .unwrap();

        let report = verify(&dir, &[]).unwrap();
        assert_eq!(report.get("status").unwrap().text(), Some("verified"));
        assert!(report.get("digests_verified").unwrap().number().unwrap() >= 4.0);
        assert!(report.get("replays_verified").unwrap().number().unwrap() >= 1.0);

        let file_report = verify(&dir.join("analysis.json"), &[]).unwrap();
        assert_eq!(file_report.get("status").unwrap().text(), Some("verified"));

        // Tamper one byte in analysis.json without updating manifest.json
        let tampered = receipt_bytes.replace("consistent", "tampered!!");
        fs::write(dir.join("analysis.json"), tampered).unwrap();
        let failed = verify(&dir, &[]).unwrap();
        assert_eq!(failed.get("status").unwrap().text(), Some("failed"));
        assert!(
            matches!(failed.get("failures"), Some(Value::Array(f)) if !f.is_empty()),
            "tampered bundle must report failures"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
