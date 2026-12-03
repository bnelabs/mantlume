//! Prepare a local, evidence-bound edit to one manuscript block.

use crate::{Evidence, Result, digest, evidence_bytes, layout, verify_prose};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    kind: String,
    block: usize,
    replacement: String,
}

struct Input {
    layout_sha256: String,
    evidence_sha256: String,
    evidence: Value,
    layout: layout::Manuscript,
}

fn open(evidence_path: &Path, layout_path: &Path) -> Result<Input> {
    let evidence_bytes = evidence_bytes(evidence_path.as_os_str())?;
    let evidence = Evidence::read(&evidence_bytes)?;
    let mut bytes = Vec::new();
    File::open(layout_path)?
        .take(8_000_001)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 8_000_000 {
        return Err("Choose a manuscript layout of at most 8 MB.".into());
    }
    let layout: layout::Manuscript = serde_json::from_slice(&bytes)?;
    layout.validate(&evidence.json)?;
    Ok(Input {
        layout_sha256: digest(&bytes),
        evidence_sha256: digest(&evidence_bytes),
        evidence: evidence.json,
        layout,
    })
}

fn editable(block: &layout::Block) -> bool {
    block.enabled && matches!(block.kind.as_str(), "section" | "text")
}

pub(crate) fn context(evidence_path: &Path, layout_path: &Path) -> Result<Value> {
    let input = open(evidence_path, layout_path)?;
    let blocks = input
        .layout
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| editable(block))
        .map(|(index, block)| {
            json!({
                "index": index + 1,
                "title": block.title.chars().take(100).collect::<String>(),
                "excerpt": block.text.chars().take(320).collect::<String>(),
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "kind":"edit-manuscript",
        "target_sha256":input.layout_sha256,
        "evidence_sha256":input.evidence_sha256,
        "blocks":blocks,
    }))
}

pub(crate) fn audit(evidence_path: &Path, layout_path: &Path) -> Result<Value> {
    let input = open(evidence_path, layout_path)?;
    verify_prose::manuscript(&input.evidence, &input.layout)
}

fn output_path(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().ok_or("Choose a new layout name.")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = parent.canonicalize()?.join(name);
    if path.symlink_metadata().is_ok() {
        return Err("Choose a new file for the reviewed layout.".into());
    }
    Ok(path)
}

fn diff(before: &str, after: &str) -> String {
    let before: Vec<_> = before.split('\n').collect();
    let after: Vec<_> = after.split('\n').collect();
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut lines = vec![format!("@@ line {} of block @@", prefix + 1)];
    lines.extend(
        before[prefix..before.len() - suffix]
            .iter()
            .map(|line| format!("- {line}")),
    );
    lines.extend(
        after[prefix..after.len() - suffix]
            .iter()
            .map(|line| format!("+ {line}")),
    );
    lines.join("\n")
}

pub(crate) fn run(
    evidence_path: &Path,
    layout_path: &Path,
    destination: &Path,
    approval: Option<&str>,
) -> Result<()> {
    let mut input = Vec::new();
    io::stdin().take(55_001).read_to_end(&mut input)?;
    let output = prepare_and_apply(evidence_path, layout_path, destination, approval, &input)?;
    println!("{output}");
    Ok(())
}

fn prepare_and_apply(
    evidence_path: &Path,
    layout_path: &Path,
    destination: &Path,
    approval: Option<&str>,
    raw_edit: &[u8],
) -> Result<Value> {
    if raw_edit.len() > 55_000 {
        return Err("Use a manuscript edit of at most 55 kB.".into());
    }
    let edit: Edit = serde_json::from_slice(raw_edit)?;
    if edit.kind != "edit-manuscript" || edit.replacement.trim().is_empty() {
        return Err("Choose one manuscript block and replacement prose.".into());
    }
    let destination = output_path(destination)?;
    let mut input = open(evidence_path, layout_path)?;
    let block = edit
        .block
        .checked_sub(1)
        .and_then(|index| input.layout.blocks.get_mut(index))
        .filter(|block| editable(block))
        .ok_or("Choose one of the enabled prose blocks.")?;
    if block.text == edit.replacement {
        return Err("The proposed replacement equals the original text.".into());
    }
    let difference = diff(&block.text, &edit.replacement);
    let block_title = block.title.clone();
    block.text = edit.replacement;
    input.layout.validate(&input.evidence)?;
    let verification = verify_prose::manuscript(&input.evidence, &input.layout)?;
    let new_layout = serde_json::to_vec_pretty(&input.layout)?;
    let proof = json!({
        "format":"palikoi-manuscript-edit-preview/1",
        "block":edit.block,
        "title":block_title,
        "diff":difference,
        "evidence_sha256":input.evidence_sha256,
        "original_layout_sha256":input.layout_sha256,
        "new_layout_sha256":digest(&new_layout),
        "destination":destination,
        "prose_verification":verification,
    });
    let sha = digest(&serde_json::to_vec(&proof)?);
    if let Some(approved) = approval {
        if approved != sha {
            return Err(
                "The layout, evidence, edit or destination changed. Review a new preview.".into(),
            );
        }
        craft_atomic::write_new(&destination, &new_layout)?;
    }
    Ok(json!({"approval_sha256":sha, "review":proof, "saved":approval.is_some()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "palikoi-manuscript-edit-test-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create scratch dir: {error}"),
                }
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_fixture(scratch: &Scratch) -> (PathBuf, PathBuf) {
        let project = r#"{"format":"mantlume-project/2","pack_pins":[]}"#;
        let project_sha = digest(project.as_bytes());
        let evidence = format!(
            r#"{{
                "format":"palikoi-paper-evidence/1",
                "project":{project},
                "pinned_project_canonical_sha256":"{project_sha}",
                "references":[{{"key":"observed","citation":"Field study","url":"https://example.invalid/ref"}}],
                "analysis":{{"sample_id":"S1","mean_age_ma":42.5}}
            }}"#
        );
        let manuscript = json!({
            "format": "palikoi-manuscript/1",
            "project_sha256": project_sha,
            "title": "Test manuscript",
            "blocks": [
                {"kind": "section", "title": "Introduction", "text": "Line one\nSample S1 is 42.5 Ma [[observed]].", "key": "", "enabled": true},
                {"kind": "text", "title": "Disabled note", "text": "Hidden text", "key": "", "enabled": false},
                {"kind": "table", "title": "Summary table", "text": "Table description", "key": "assay", "enabled": true}
            ],
            "references": [
                {"id": "observed", "authors": "Author", "year": "2025", "title": "Field study", "source": "Journal", "url": "https://example.invalid/ref"}
            ]
        });
        let evidence_path = scratch.0.join("evidence.json");
        let layout_path = scratch.0.join("manuscript.json");
        fs::write(&evidence_path, evidence).unwrap();
        fs::write(
            &layout_path,
            serde_json::to_vec_pretty(&manuscript).unwrap(),
        )
        .unwrap();
        (evidence_path, layout_path)
    }

    #[test]
    fn context_audit_preview_and_approval_flow() {
        let scratch = Scratch::new();
        let (evidence_path, layout_path) = write_fixture(&scratch);

        let ctx = context(&evidence_path, &layout_path).unwrap();
        assert_eq!(ctx["kind"], "edit-manuscript");
        let blocks = ctx["blocks"].as_array().unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["index"], 1);
        assert_eq!(blocks[0]["title"], "Introduction");

        let checked = audit(&evidence_path, &layout_path).unwrap();
        assert_eq!(checked["format"], "palikoi-prose-verification/1");
        assert_eq!(checked["status"], "checks-passed");

        let d = diff("a\nb\nc", "a\nx\nc");
        assert!(d.contains("@@ line 2 of block @@"));
        assert!(d.contains("- b"));
        assert!(d.contains("+ x"));

        let destination = scratch.0.join("reviewed-layout.json");
        let edit_bytes = serde_json::to_vec(&json!({
            "kind": "edit-manuscript",
            "block": 1,
            "replacement": "Line one\nSample S1 is 42.5 Ma [[observed]].\nAdded verified sentence."
        }))
        .unwrap();

        let preview = prepare_and_apply(
            &evidence_path,
            &layout_path,
            &destination,
            None,
            &edit_bytes,
        )
        .unwrap();
        assert_eq!(preview["saved"], false);
        assert!(!destination.exists());
        assert!(
            preview["review"]["diff"]
                .as_str()
                .unwrap()
                .contains("+ Added verified sentence.")
        );
        assert_eq!(
            preview["review"]["prose_verification"]["status"],
            "checks-passed"
        );
        let approval = preview["approval_sha256"].as_str().unwrap().to_owned();

        assert!(
            prepare_and_apply(
                &evidence_path,
                &layout_path,
                &destination,
                Some("wrong-digest"),
                &edit_bytes
            )
            .is_err()
        );
        assert!(!destination.exists());

        for bad in [
            json!({"kind": "edit-manuscript", "block": 1, "replacement": "Line one\nSample S1 is 42.5 Ma [[observed]]."}),
            json!({"kind": "edit-manuscript", "block": 2, "replacement": "Disabled"}),
            json!({"kind": "edit-manuscript", "block": 3, "replacement": "Table"}),
        ] {
            let bytes = serde_json::to_vec(&bad).unwrap();
            assert!(
                prepare_and_apply(&evidence_path, &layout_path, &destination, None, &bytes)
                    .is_err()
            );
        }

        let applied = prepare_and_apply(
            &evidence_path,
            &layout_path,
            &destination,
            Some(&approval),
            &edit_bytes,
        )
        .unwrap();
        assert_eq!(applied["saved"], true);
        assert!(destination.is_file());
        let saved: layout::Manuscript =
            serde_json::from_slice(&fs::read(&destination).unwrap()).unwrap();
        assert!(saved.blocks[0].text.contains("Added verified sentence."));

        assert!(
            prepare_and_apply(
                &evidence_path,
                &layout_path,
                &destination,
                Some(&approval),
                &edit_bytes
            )
            .is_err()
        );
    }
}
