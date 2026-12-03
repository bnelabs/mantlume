use crate::{Result, array, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod exchange;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Style {
    #[default]
    Harvard,
    Agu,
    Gsa,
    Nature,
    Elsevier,
}

impl Style {
    pub(crate) fn is_harvard(&self) -> bool {
        *self == Self::Harvard
    }

    pub(crate) fn read(input: &str) -> Result<Self> {
        match input {
            "harvard" => Ok(Self::Harvard),
            "agu" => Ok(Self::Agu),
            "gsa" => Ok(Self::Gsa),
            "nature" => Ok(Self::Nature),
            "elsevier" => Ok(Self::Elsevier),
            _ => Err("Choose harvard, agu, gsa, nature or elsevier.".into()),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Harvard => "Cite Them Right Harvard",
            Self::Agu => "AGU author–date",
            Self::Gsa => "GSA author–date",
            Self::Nature => "Nature numbered",
            Self::Elsevier => "Elsevier author–date",
        }
    }

    pub(crate) fn guide(self) -> &'static str {
        match self {
            Self::Harvard => {
                "https://university.open.ac.uk/library/referencing-and-plagiarism/quick-guide-to-harvard-referencing-cite-them-right"
            }
            Self::Agu => "https://www.agu.org/publications/authors/journals/grammar-style-guide",
            Self::Gsa => "https://archive.geosociety.org/GSA/GSA/Pubs/ref-guide-examples.aspx",
            Self::Nature => "https://www.nature.com/nature/for-authors/formatting-guide",
            Self::Elsevier => {
                "https://www.sciencedirect.com/journal/earth-and-planetary-science-letters/publish/guide-for-authors"
            }
        }
    }
}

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

    fn short_names(&self, style: Style, narrative: bool) -> String {
        let names = self.names();
        let last = |name: &str| {
            name.split_once(',')
                .map_or(name, |(family, _)| family)
                .to_owned()
        };
        let threshold = if style == Style::Harvard { 4 } else { 3 };
        if names.len() >= threshold {
            return format!("{} et al.", last(names[0]));
        }
        let names = names.into_iter().map(last).collect::<Vec<_>>();
        if !narrative && style == Style::Agu && names.len() == 2 {
            names.join(" & ")
        } else {
            joined(&names.iter().map(String::as_str).collect::<Vec<_>>())
        }
    }

    fn date(&self) -> &str {
        if self.year.is_empty() {
            "no date"
        } else {
            &self.year
        }
    }

    fn label(&self, style: Style, narrative: bool) -> String {
        if self.authors.is_empty() {
            self.title.clone()
        } else {
            self.short_names(style, narrative)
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

pub(crate) fn citation_ids(input: &str) -> Result<Vec<&str>> {
    Ok(parts(input)?
        .into_iter()
        .filter_map(|(_, tag)| tag.map(|tag| citation(tag).1))
        .collect())
}

pub(crate) struct Citations<'a> {
    citations: BTreeMap<&'a str, (&'a Reference, String)>,
    ordered: Vec<&'a Reference>,
    style: Style,
}

impl<'a> Citations<'a> {
    pub(crate) fn new<'text>(
        refs: &'a [Reference],
        text: impl IntoIterator<Item = &'text str>,
        style: Style,
    ) -> Result<Self> {
        let mut records = BTreeMap::new();
        for source in refs {
            source.validate()?;
            if records.insert(source.id.as_str(), source).is_some() {
                return Err(format!("Duplicate reference {}.", source.id).into());
            }
        }
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        for input in text {
            for (_, token) in parts(input)? {
                if let Some(token) = token {
                    let id = citation(token).1;
                    if seen.insert(id) {
                        selected.push(id);
                    }
                }
            }
        }
        let mut ordered = selected
            .into_iter()
            .filter_map(|id| records.get(id).copied())
            .collect::<Vec<_>>();
        if style == Style::Nature {
            let citations = ordered
                .iter()
                .enumerate()
                .map(|(index, source)| (source.id.as_str(), (*source, (index + 1).to_string())))
                .collect();
            return Ok(Self {
                citations,
                ordered,
                style,
            });
        }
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
                .entry((r.label(style, true).to_lowercase(), r.date()))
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
        Ok(Self {
            citations,
            ordered,
            style,
        })
    }

    pub(crate) fn inlines(&self, text: &str) -> Result<Vec<Run>> {
        let mut runs = Vec::new();
        for (before, tag) in parts(text)? {
            if !before.is_empty() {
                runs.push(Run::plain(before));
            }
            let Some(tag) = tag else { continue };
            let (narrative, id, locator) = citation(tag);
            let Some((source, date)) = self.citations.get(id) else {
                runs.push(Run::plain(format!("[Unverified citation: {tag}]")));
                continue;
            };
            let suffix = if locator.is_empty() {
                String::new()
            } else {
                format!(", {locator}")
            };
            if self.style == Style::Nature {
                if narrative {
                    runs.push(Run::plain(source.label(self.style, true)));
                }
                let number: String = date
                    .bytes()
                    .map(|digit| {
                        ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][(digit - b'0') as usize]
                    })
                    .collect();
                runs.push(if source.url.is_empty() {
                    Run::plain(number)
                } else {
                    Run::link(number, &source.url)
                });
                if !locator.is_empty() {
                    runs.push(Run::plain(format!(" ({locator})")));
                }
                continue;
            }
            let label = source.label(self.style, narrative);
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
                if self.style != Style::Harvard {
                    return journal_reference(r, &names, date, self.style);
                }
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

fn journal_reference(source: &Reference, names: &[&str], date: &str, style: Style) -> Vec<Run> {
    let separator = if matches!(style, Style::Agu | Style::Nature) {
        " & "
    } else {
        " and "
    };
    let all = |names: &[&str]| match names {
        [first @ .., last] if !first.is_empty() => format!("{}{separator}{last}", first.join(", ")),
        [only] => (*only).to_owned(),
        _ => String::new(),
    };
    let authors = match style {
        Style::Nature if names.len() > 5 => format!("{} et al.", names[0]),
        Style::Gsa if names.len() > 10 => format!("{} et al.", names[0]),
        Style::Agu if names.len() >= 8 => format!("{}, et al.", names[..6].join(", ")),
        Style::Elsevier => names.join(", "),
        _ => all(names),
    };
    let mut runs = Vec::new();
    if style == Style::Nature {
        runs.push(Run::plain(format!("{date}. ")));
        if !authors.is_empty() {
            runs.push(Run::plain(format!("{authors} ")));
        }
        runs.push(Run::plain(format!(
            "{}. ",
            source.title.trim_end_matches('.')
        )));
    } else if authors.is_empty() {
        runs.push(Run::plain(format!("{} ({date}). ", source.title)));
    } else {
        let prefix = match style {
            Style::Gsa => format!("{authors}, {date}, {}: ", source.title),
            Style::Elsevier => format!("{authors}, {date}. {}. ", source.title),
            _ => format!("{authors} ({date}). {}. ", source.title),
        };
        runs.push(Run::plain(prefix));
    }
    if !source.publication.is_empty() {
        runs.push(italic(&source.publication));
    }
    if !source.details.is_empty() {
        runs.push(Run::plain(format!(", {}", source.details)));
    }
    if style == Style::Nature {
        runs.push(Run::plain(format!(" ({}).", source.date())));
    }
    if !source.url.is_empty() {
        runs.push(Run::plain(" "));
        runs.push(Run::link(&source.url, &source.url));
    }
    runs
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
        let harvard = Citations::new(&entries, [input], Style::Harvard).unwrap();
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
        let missing = Citations::new(&entries, ["[[missing]]"], Style::Harvard).unwrap();
        assert!(missing.ordered.is_empty());
        assert_eq!(
            missing.inlines("[[missing]]").unwrap()[0].text,
            "[Unverified citation: missing]"
        );
    }
}
