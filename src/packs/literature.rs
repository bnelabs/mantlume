use crate::json::{self, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

fn screen() -> &'static Value {
    static SCREEN: OnceLock<Value> = OnceLock::new();
    SCREEN.get_or_init(|| {
        json::parse(include_str!(
            "../../assets/geology-literature-screen-2026-12.json"
        ))
        .expect("verified literature screen")
    })
}

pub(crate) fn field_text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::text).unwrap_or("")
}

pub(crate) fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    if let Some(Value::Array(rows)) = value.get(key) {
        rows
    } else {
        &[]
    }
}

fn dataset_rows() -> &'static [Value] {
    screen()
        .get("dataset_inventory")
        .map(|inventory| array(inventory, "datasets"))
        .unwrap_or_default()
}

pub(crate) fn datasets(query: Option<&str>) -> Value {
    let query = query.unwrap_or("").trim().to_lowercase();
    let records = dataset_rows()
        .iter()
        .filter(|item| {
            query.is_empty()
                || [
                    "doi",
                    "title",
                    "publisher",
                    "reuse_status",
                    "primary_publication_doi",
                ]
                .iter()
                .any(|key| field_text(item, key).to_lowercase().contains(&query))
                || array(item, "creators").iter().any(|name| {
                    name.text()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&query)
                })
        })
        .cloned()
        .collect();
    Value::Array(records)
}

pub(crate) fn researcher_datasets(profile: &Value) -> Vec<&'static Value> {
    let papers: BTreeSet<_> = array(profile, "papers")
        .iter()
        .map(|paper| field_text(paper, "doi"))
        .collect();
    dataset_rows()
        .iter()
        .filter(|dataset| {
            array(dataset, "paper_links")
                .iter()
                .any(|link| papers.contains(field_text(link, "paper_doi")))
                || array(dataset, "indexed_dataset_creators")
                    .iter()
                    .any(|creator| {
                        field_text(creator, "openalex") == field_text(profile, "openalex")
                    })
        })
        .collect()
}

struct Paper<'a> {
    paper: &'a Value,
    authors: Vec<&'a Value>,
}

pub(crate) fn search(query: &str) -> Vec<Value> {
    let review = screen();
    let mut papers = BTreeMap::new();
    for researcher in array(review, "authors") {
        for paper in array(researcher, "papers") {
            papers
                .entry(field_text(paper, "doi"))
                .or_insert_with(|| Paper {
                    paper,
                    authors: Vec::new(),
                })
                .authors
                .push(researcher);
        }
    }
    let query = query.trim().to_lowercase();
    let matches = review
        .get("data_verification")
        .map(|data| array(data, "matches"))
        .unwrap_or_default();
    let products = array(review, "additional_verified_products");
    let mut dataset_lookup = BTreeMap::<&str, Vec<&Value>>::new();
    for dataset in dataset_rows() {
        for link in array(dataset, "paper_links") {
            let doi = field_text(link, "paper_doi");
            let linked = dataset_lookup.entry(doi).or_default();
            if linked.last() != Some(&dataset) {
                linked.push(dataset);
            }
        }
    }
    let mut found = Vec::new();
    for (doi, entry) in papers {
        if !query.is_empty()
            && !doi.contains(&query)
            && !field_text(entry.paper, "title")
                .to_lowercase()
                .contains(&query)
            && !entry
                .authors
                .iter()
                .any(|author| field_text(author, "name").to_lowercase().contains(&query))
        {
            continue;
        }
        let archive = matches.iter().find(|row| field_text(row, "doi") == doi);
        let product = products.iter().find(|row| {
            array(row, "dois")
                .iter()
                .any(|item| item.text() == Some(doi))
        });
        let datasets = dataset_lookup.remove(doi).unwrap_or_default();
        if query.is_empty() && archive.is_none() && product.is_none() && datasets.is_empty() {
            continue;
        }
        let status = if archive.is_some_and(|row| row.get("date_records").is_some()) {
            "Mapped dates available in the zircon literature pack"
        } else if product.is_some() {
            "Linked to a verified publisher data product"
        } else if archive.is_some() {
            "Archive match without qualifying dated coordinates"
        } else if !datasets.is_empty() {
            "Publisher-listed research datasets with source terms"
        } else {
            "Bibliography screen only"
        };
        found.push(Value::object([
            ("paper", entry.paper.clone()),
            (
                "indexed_authors",
                Value::Array(
                    entry
                        .authors
                        .iter()
                        .map(|author| {
                            Value::object([
                                ("name", field_text(author, "name").into()),
                                ("openalex", field_text(author, "openalex").into()),
                                ("rank", author.get("rank").cloned().unwrap_or(Value::Null)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("status", status.into()),
            (
                "zircon_archive_reference",
                archive.cloned().unwrap_or(Value::Null),
            ),
            (
                "related_data_product",
                product.cloned().unwrap_or(Value::Null),
            ),
            (
                "dataset_links",
                Value::Array(datasets.into_iter().cloned().collect()),
            ),
        ]));
    }
    found
}

pub(crate) fn researchers(query: Option<&str>) -> Value {
    let query = query.unwrap_or("").trim().to_lowercase();
    let profiles = array(screen(), "authors")
        .iter()
        .filter(|author| {
            if let Some(rank) = query.strip_prefix("rank:") {
                return rank.trim().parse::<f64>().ok()
                    == author.get("rank").and_then(Value::number);
            }
            query.is_empty()
                || ["name", "openalex", "orcid", "leading_topic_subfield"]
                    .iter()
                    .any(|key| field_text(author, key).to_lowercase().contains(&query))
                || array(author, "indexed_institutions").iter().any(|entry| {
                    field_text(entry, "display_name")
                        .to_lowercase()
                        .contains(&query)
                })
        })
        .cloned()
        .map(|mut author| {
            let dois = researcher_datasets(&author)
                .into_iter()
                .map(|dataset| field_text(dataset, "doi").into())
                .collect();
            if let Value::Object(fields) = &mut author {
                fields.insert("related_dataset_dois".into(), Value::Array(dois));
            }
            author
        })
        .collect();
    Value::Array(profiles)
}

pub(crate) fn report(query: Option<&str>) -> Value {
    query.map_or_else(|| screen().clone(), |query| Value::Array(search(query)))
}

pub(crate) fn keskin() -> Result<&'static Value, String> {
    static KESKIN: OnceLock<Result<Value, String>> = OnceLock::new();
    KESKIN
        .get_or_init(|| json::parse(&crate::reference_data::KESKIN.text()?))
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn keskin_report(id: Option<&str>) -> Result<Value, String> {
    let study = keskin()?;
    let Some(id) = id else {
        return Ok(study.clone());
    };
    let record = array(study, "records")
        .iter()
        .find(|row| field_text(row, "sample_id").eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("The Keskin table does not contain {id}."))?;
    let mut source = study.clone();
    if let Value::Object(fields) = &mut source {
        fields.remove("records");
    }
    let age = record
        .get("age_ma")
        .and_then(Value::number)
        .ok_or_else(|| format!("The Keskin record {id} has no numerical age."))?;
    Ok(Value::object([
        ("source", source),
        ("record", record.clone()),
        ("timescale", crate::timescale::chart().report(Some(age))?),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_screen_and_keskin_records_support_documented_controls() {
        let authors = array(screen(), "authors");
        assert_eq!(authors.len(), 500);
        assert_eq!(
            authors
                .iter()
                .map(|a| array(a, "papers").len())
                .sum::<usize>(),
            1496
        );
        let Value::Array(langmuir) = researchers(Some("rank:215")) else {
            panic!("ranked profiles")
        };
        assert_eq!(langmuir.len(), 1);
        assert_eq!(field_text(&langmuir[0], "name"), "Charles H. Langmuir");
        assert_eq!(
            field_text(&array(&langmuir[0], "verified_datasets")[0], "doi"),
            "https://doi.org/10.1594/pangaea.857521"
        );
        assert!(
            array(&langmuir[0], "related_dataset_dois")
                .iter()
                .any(|doi| doi.text() == Some("https://doi.org/10.1594/pangaea.857521"))
        );
        let Value::Array(toluca) = datasets(Some("PANGAEA.857521")) else {
            panic!("dataset records")
        };
        assert_eq!(toluca.len(), 1);
        assert!(field_text(&toluca[0], "model_status").contains("13 published specimen rows"));
        assert_eq!(search("10.1029/2000je001364").len(), 1);
        assert!(
            search("10.1029/2000je001364")[0]
                .get("related_data_product")
                .and_then(|v| v.get("resource_url"))
                .is_some()
        );
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn keskin_records_support_documented_controls() {
        let all = keskin().unwrap();
        assert_eq!(array(all, "records").len(), 18);
        let date = keskin_report(Some("mk259")).unwrap();
        let row = date.get("record").unwrap();
        assert_eq!(row.get("age_ma").and_then(Value::number), Some(6.54));
        assert_eq!(
            row.get("uncertainty_1sigma_ma").and_then(Value::number),
            Some(0.14)
        );
        assert!(row.get("latitude").is_none());
        assert!(date.get("timescale").is_some());
    }
}
