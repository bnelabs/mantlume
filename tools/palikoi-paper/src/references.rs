use crate::{Result, array, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const STYLE: &str = "Cite Them Right Harvard";
pub(crate) const GUIDE: &str = "https://university.open.ac.uk/library/referencing-and-plagiarism/quick-guide-to-harvard-referencing-cite-them-right";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Reference {
    pub id: String,
    pub authors: String,
    pub year: String,
    pub title: String,
    pub kind: String,
    pub publication: String,
    pub details: String,
    pub url: String,
    pub accessed: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub text: String,
    pub italic: bool,
    pub link: Option<String>,
}

impl Run {
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            italic: false,
            link: None,
        }
    }

    pub(crate) fn link(text: impl Into<String>, url: &str) -> Self {
        Self {
            link: Some(url.into()),
            ..Self::plain(text)
        }
    }
}

fn italic(text: impl Into<String>) -> Run {
    Run {
        italic: true,
        ..Run::plain(text)
    }
}

pub(crate) fn web_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    matches!(scheme, "http" | "https")
        && rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|host| !host.is_empty() && !host.contains('@'))
        && !url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\\'))
}

fn joined(names: &[&str]) -> String {
    match names {
        [name] => (*name).into(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
        [] => String::new(),
    }
}

impl Reference {
    fn names(&self) -> Vec<&str> {
        self.authors
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    fn short_names(&self) -> String {
        let names = self.names();
        let last = |name: &str| {
            name.split_once(',')
                .map_or(name, |(family, _)| family)
                .to_owned()
        };
        if names.len() >= 4 {
            return format!("{} et al.", last(names[0]));
        }
        let names = names.into_iter().map(last).collect::<Vec<_>>();
        joined(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn date(&self) -> &str {
        if self.year.is_empty() {
            "no date"
        } else {
            &self.year
        }
    }

    fn label(&self) -> String {
        if self.authors.is_empty() {
            self.title.clone()
        } else {
            self.short_names()
        }
    }

    fn validate(&self) -> Result<()> {
        let id = &self.id;
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || self.title.trim().is_empty()
            || self.title.len() > 2400
            || (!self.year.is_empty()
                && (self.year.len() != 4 || !self.year.bytes().all(|c| c.is_ascii_digit())))
            || (!self.url.is_empty() && !web_url(&self.url))
            || !matches!(
                self.kind.as_str(),
                "journal" | "thesis" | "dataset" | "book" | "software" | "web"
            )
        {
            return Err(format!(
                "Check the title, kind, year, identifier and URL for reference {id}."
            )
            .into());
        }
        Ok(())
    }
}

pub(crate) fn from_evidence(evidence: &Value) -> Result<Vec<Reference>> {
    let known: BTreeMap<String, Reference> =
        serde_json::from_str(include_str!("reference-metadata.json"))?;
    let mut records = Vec::new();
    let mut number = BTreeMap::<String, usize>::new();
    for entry in array(evidence, "/references")? {
        let key = text(entry, "/key")?;
        let url = text(entry, "/url")?;
        let index = number.entry(key.into()).or_default();
        *index += 1;
        let id = if *index == 1 {
            key.into()
        } else {
            format!("{key}-{index}")
        };
        let mut record = known
            .get(&url.to_lowercase())
            .cloned()
            .unwrap_or(Reference {
                kind: "dataset".into(),
                title: text(entry, "/citation")?.into(),
                ..Reference::default()
            });
        record.id = id;
        if record.url.is_empty() {
            record.url = url.into();
        }
        records.push(record);
    }
    for (id, url) in [
        (
            "whetstone-field",
            "https://doi.org/10.1093/petrology/egad071",
        ),
        ("apollo-chemistry", "https://doi.org/10.1029/2000je001368"),
    ] {
        let relevant = match id {
            "whetstone-field" => {
                evidence
                    .pointer("/project/assay/source/layer/source_url")
                    .and_then(Value::as_str)
                    == Some("https://hdl.handle.net/1880/114190")
            }
            _ => {
                evidence
                    .pointer("/project/assay/record/attributes/assay/sample_id")
                    .and_then(Value::as_str)
                    == Some("15555")
            }
        };
        if relevant {
            let mut record = known
                .get(url)
                .ok_or("Missing a pinned bibliography entry.")?
                .clone();
            record.id = id.into();
            record.url = url.into();
            records.push(record);
        }
    }
    Ok(records)
}

fn parts(input: &str) -> Result<Vec<(&str, Option<&str>)>> {
    let mut entries = Vec::new();
    let mut rest = input;
    while let Some((before, tag)) = rest.split_once("[[") {
        entries.push((before, None));
        let Some((key, after)) = tag.split_once("]]") else {
            return Err("Close citations with ]].".into());
        };
        entries.push(("", Some(key)));
        rest = after;
    }
    entries.push((rest, None));
    Ok(entries)
}

fn citation(tag: &str) -> (bool, &str, &str) {
    let narrative = tag.starts_with('!');
    let stripped = tag.strip_prefix('!').unwrap_or(tag);
    let (id, locator) = stripped.split_once('|').unwrap_or((stripped, ""));
    (narrative, id.trim(), locator.trim())
}

pub(crate) struct Harvard<'a> {
    citations: BTreeMap<&'a str, (&'a Reference, String)>,
    ordered: Vec<&'a Reference>,
}

impl<'a> Harvard<'a> {
    pub(crate) fn new<'text>(
        refs: &'a [Reference],
        text: impl IntoIterator<Item = &'text str>,
    ) -> Result<Self> {
        let mut records = BTreeMap::new();
        for source in refs {
            source.validate()?;
            if records.insert(source.id.as_str(), source).is_some() {
                return Err(format!("Duplicate reference {}.", source.id).into());
            }
        }
        let mut selected = BTreeSet::new();
        for input in text {
            for (_, token) in parts(input)? {
                if let Some(token) = token {
                    selected.insert(citation(token).1);
                }
            }
        }
        let mut ordered = selected
            .into_iter()
            .map(|id| {
                records
                    .get(id)
                    .copied()
                    .ok_or_else(|| format!("Citation {id} does not match a reference."))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ordered.sort_by_cached_key(|r| {
            let author = if r.authors.is_empty() {
                &r.title
            } else {
                &r.authors
            };
            (
                author.to_lowercase(),
                r.date().to_owned(),
                r.title.to_lowercase(),
            )
        });
        let mut groups = BTreeMap::<(String, &str), Vec<&Reference>>::new();
        for r in &ordered {
            groups
                .entry((r.label().to_lowercase(), r.date()))
                .or_default()
                .push(r);
        }
        let mut citations = BTreeMap::new();
        for ((_, date), group) in groups {
            if group.len() > 26 {
                return Err("More than 26 cited records share an author–date label.".into());
            }
            for (index, source) in group.iter().enumerate() {
                let date = if group.len() > 1 {
                    let separator = if source.year.is_empty() { "-" } else { "" };
                    format!("{date}{separator}{}", (b'a' + index as u8) as char)
                } else {
                    date.to_owned()
                };
                citations.insert(source.id.as_str(), (*source, date));
            }
        }
        Ok(Self { citations, ordered })
    }

    pub(crate) fn inlines(&self, text: &str) -> Result<Vec<Run>> {
        let mut runs = Vec::new();
        for (before, tag) in parts(text)? {
            if !before.is_empty() {
                runs.push(Run::plain(before));
            }
            let Some(tag) = tag else { continue };
            let (narrative, id, locator) = citation(tag);
            let (source, date) = self
                .citations
                .get(id)
                .ok_or_else(|| format!("Citation {id} does not match a reference."))?;
            let suffix = if locator.is_empty() {
                String::new()
            } else {
                format!(", {locator}")
            };
            let label = source.label();
            if !narrative {
                runs.push(Run::plain("("));
            }
            let mut name = if source.authors.is_empty() {
                italic(label)
            } else {
                Run::plain(label)
            };
            if !source.url.is_empty() {
                name.link = Some(source.url.clone());
            }
            runs.push(name);
            runs.push(Run::plain(if narrative {
                format!(" ({date}{suffix})")
            } else {
                format!(", {date}{suffix})")
            }));
        }
        Ok(runs)
    }

    pub(crate) fn bibliography(&self) -> Vec<Vec<Run>> {
        self.ordered
            .iter()
            .map(|r| {
                let date = &self.citations[r.id.as_str()].1;
                let names = r.names();
                let mut runs = Vec::new();
                if names.is_empty() {
                    runs.push(italic(&r.title));
                    runs.push(Run::plain(format!(" ({date})")));
                } else {
                    let byline = if names.len() >= 4 {
                        format!("{} et al.", names[0])
                    } else {
                        joined(&names)
                    };
                    runs.push(Run::plain(format!("{byline} ({date}) ")));
                    if r.kind == "journal" {
                        runs.push(Run::plain(format!("‘{}’", r.title)));
                    } else {
                        runs.push(italic(&r.title));
                    }
                }
                if !r.publication.is_empty() {
                    if r.kind == "journal" {
                        runs.push(Run::plain(", "));
                        runs.push(italic(&r.publication));
                    } else {
                        runs.push(Run::plain(format!(". {}", r.publication)));
                    }
                }
                if !r.details.is_empty() {
                    runs.push(Run::plain(format!(", {}", r.details)));
                }
                if !r.url.is_empty() {
                    runs.push(Run::plain(". Available at: "));
                    runs.push(Run::link(&r.url, &r.url));
                }
                if !r.accessed.is_empty() {
                    runs.push(Run::plain(format!(" (Accessed: {})", r.accessed)));
                }
                runs.push(Run::plain("."));
                runs
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn author_year_suffixes_follow_bibliography_order_and_keep_source_links() {
        let reference = |id: &str, title: &str| Reference {
            id: id.into(),
            authors: "Green, E.".into(),
            year: "2016".into(),
            title: title.into(),
            kind: "journal".into(),
            publication: "Example Journal".into(),
            url: format!("https://example.invalid/{id}"),
            ..Reference::default()
        };
        let entries = [
            reference("later", "Zoned sites"),
            reference("first", "Amphibolite"),
            reference("unused", "Another article"),
        ];
        let input = "[[later|p. 5]] and [[!first]]";
        let harvard = Harvard::new(&entries, [input]).unwrap();
        let runs = harvard.inlines(input).unwrap();
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            "(Green, 2016b, p. 5) and Green (2016a)"
        );
        assert_eq!(
            runs.iter()
                .filter_map(|run| run.link.as_deref())
                .collect::<Vec<_>>(),
            [
                "https://example.invalid/later",
                "https://example.invalid/first"
            ],
        );
        let bibliography = harvard.bibliography();
        assert_eq!(bibliography.len(), 2);
        assert!(
            bibliography[0]
                .iter()
                .any(|run| run.text == "‘Amphibolite’")
        );
        assert!(
            bibliography[0]
                .iter()
                .any(|run| run.italic && run.text == "Example Journal")
        );
        assert!(Harvard::new(&entries, ["[[missing]]"]).is_err());
    }
}
