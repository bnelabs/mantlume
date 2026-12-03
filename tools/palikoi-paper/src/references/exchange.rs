use super::Reference;
use crate::{Bundle, Result};
use serde_json::{Value, json};
use std::fmt::Write as _;

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn doi(source: &Reference) -> Option<&str> {
    source
        .url
        .strip_prefix("https://doi.org/")
        .or_else(|| source.url.strip_prefix("http://doi.org/"))
        .filter(|doi| doi.starts_with("10.") && doi.contains('/') && !doi.contains(['?', '#']))
}

fn bib_literal(text: &str) -> String {
    let mut output = String::new();
    for ch in line(text).chars() {
        match ch {
            '\\' => output.push_str(r"\textbackslash{}"),
            '~' => output.push_str(r"\textasciitilde{}"),
            '^' => output.push_str(r"\textasciicircum{}"),
            '{' | '}' | '%' | '&' | '_' | '$' | '#' => {
                output.push('\\');
                output.push(ch);
            }
            _ => output.push(ch),
        }
    }
    output
}

fn bib(refs: &[Reference]) -> String {
    let mut output = String::new();
    for source in refs {
        let kind = match source.kind.as_str() {
            "journal" => "article",
            "book" => "book",
            "thesis" => "phdthesis",
            _ => "misc",
        };
        let _ = writeln!(output, "@{kind}{{{},", source.id);
        let authors = source
            .names()
            .iter()
            .map(|name| {
                if name.contains(',') {
                    bib_literal(name)
                } else {
                    format!("{{{}}}", bib_literal(name))
                }
            })
            .collect::<Vec<_>>()
            .join(" and ");
        if !authors.is_empty() {
            let _ = writeln!(output, "  author = {{{authors}}},");
        }
        for (field, text) in [
            ("title", source.title.as_str()),
            ("year", source.year.as_str()),
            (
                if kind == "article" {
                    "journal"
                } else {
                    "publisher"
                },
                source.publication.as_str(),
            ),
            ("note", source.details.as_str()),
            ("doi", doi(source).unwrap_or("")),
            ("url", source.url.as_str()),
        ] {
            if !text.is_empty() {
                let _ = writeln!(output, "  {field} = {{{}}},", bib_literal(text));
            }
        }
        output.push_str("}\n\n");
    }
    output
}

fn ris(refs: &[Reference]) -> String {
    let mut output = String::new();
    for source in refs {
        let kind = match source.kind.as_str() {
            "journal" => "JOUR",
            "book" => "BOOK",
            "thesis" => "THES",
            "dataset" => "DATA",
            "software" => "COMP",
            _ => "ELEC",
        };
        let _ = writeln!(output, "TY  - {kind}\nID  - {}", source.id);
        for author in source.names() {
            let _ = writeln!(output, "AU  - {}", line(author));
        }
        for (field, value) in [
            ("TI", source.title.as_str()),
            ("PY", source.year.as_str()),
            ("T2", source.publication.as_str()),
            ("N1", source.details.as_str()),
            ("UR", source.url.as_str()),
            ("DO", doi(source).unwrap_or("")),
        ] {
            if !value.is_empty() {
                let _ = writeln!(output, "{field}  - {}", line(value));
            }
        }
        output.push_str("ER  - \n\n");
    }
    output
}

fn csl(refs: &[Reference]) -> Value {
    Value::Array(
        refs.iter()
            .map(|source| {
                let kind = match source.kind.as_str() {
                    "journal" => "article-journal",
                    "book" => "book",
                    "thesis" => "thesis",
                    "dataset" => "dataset",
                    "software" => "software",
                    _ => "webpage",
                };
                let mut record = json!({ "id": source.id, "type": kind, "title": source.title });
                let authors: Vec<_> = source
                    .names()
                    .into_iter()
                    .map(|author| {
                        if let Some((family, given)) = author.split_once(',') {
                            json!({"family":family.trim(), "given":given.trim()})
                        } else {
                            json!({"literal":author})
                        }
                    })
                    .collect();
                if !authors.is_empty() {
                    record["author"] = authors.into();
                }
                if let Ok(year) = source.year.parse::<u16>() {
                    record["issued"] = json!({"date-parts":[[year]]});
                }
                for (field, text) in [
                    ("container-title", source.publication.as_str()),
                    ("note", source.details.as_str()),
                    ("DOI", doi(source).unwrap_or("")),
                    ("URL", source.url.as_str()),
                ] {
                    if !text.is_empty() {
                        record[field] = text.into();
                    }
                }
                record
            })
            .collect(),
    )
}

pub(crate) fn write(refs: &[Reference], bundle: &mut Bundle) -> Result<()> {
    bundle.write("references.bib", bib(refs).as_bytes())?;
    bundle.write("references.ris", ris(refs).as_bytes())?;
    bundle.write(
        "references.csl.json",
        &serde_json::to_vec_pretty(&csl(refs))?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interchange_preserves_metadata_and_escapes_format_delimiters() {
        let entries = [Reference {
            id: "control".into(),
            authors: "Green, E.; Survey Office".into(),
            year: "2016".into(),
            title: "Phase {A} & melt\nproperties".into(),
            kind: "journal".into(),
            publication: "Example Journal".into(),
            url: "https://doi.org/10.1234/control".into(),
            ..Reference::default()
        }];
        let bib = bib(&entries);
        assert!(bib.contains(r"Phase \{A\} \& melt properties"));
        assert!(bib.contains("Green, E. and {Survey Office}"));
        let ris = ris(&entries);
        assert!(ris.starts_with("TY  - JOUR\n"));
        assert!(ris.contains("DO  - 10.1234/control\nER  - \n"));
        let csl = csl(&entries);
        assert_eq!(csl[0]["DOI"], "10.1234/control");
        assert_eq!(csl[0]["author"][1]["literal"], "Survey Office");
        assert_eq!(csl[0]["issued"]["date-parts"][0][0], 2016);
    }
}
