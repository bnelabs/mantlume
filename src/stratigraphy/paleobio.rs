//! Paleobiogeography from pinned fossil occurrences and explicit plate assignments.

use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    numerics::ln,
    packs::{Dataset, Pack},
    research::{bounded, count, receipt},
    timescale,
    uq::SplitMix64,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FORMAT: &str = "palikoi-paleobiogeography/1";

fn pack<'a>(installed: &[&'a Pack], pin: &Value) -> Result<&'a Pack, String> {
    fields(
        pin,
        "paleobiogeography pack pin",
        &["pack_id", "version", "manifest_sha256"],
    )?;
    let id = label(pin, "pack_id")?;
    let version = label(pin, "version")?;
    let hash = label(pin, "manifest_sha256")?;
    let mut matching = installed
        .iter()
        .copied()
        .filter(|p| p.id == id && p.version == version && p.manifest_sha256() == hash);
    matching
        .next()
        .filter(|_| matching.next().is_none())
        .ok_or_else(|| format!("Install the uniquely pinned pack {id} {version}, SHA-256 {hash}."))
}

fn subsample(
    counts: &BTreeMap<String, usize>,
    quorum: f64,
    trials: usize,
    random: &mut SplitMix64,
) -> (f64, Value) {
    let mut occurrences: Vec<_> = counts
        .values()
        .enumerate()
        .flat_map(|(i, &n)| std::iter::repeat_n(i, n))
        .collect();
    let singletons = counts.values().filter(|&&count| count == 1).count();
    if occurrences.is_empty() {
        return (0.0, Value::Null);
    }
    let coverage = 1.0 - singletons as f64 / occurrences.len() as f64;
    if coverage < quorum {
        return (coverage, Value::Null);
    }
    let frequency: Vec<_> = counts
        .values()
        .map(|&n| {
            if n > 1 {
                n as f64 / occurrences.len() as f64
            } else {
                0.0
            }
        })
        .collect();
    let mut total = 0;
    for _ in 0..trials {
        let mut seen = vec![false; counts.len()];
        let mut covered = 0.0;
        for i in 0..occurrences.len() {
            let j = i + (random.next() % (occurrences.len() - i) as u64) as usize;
            occurrences.swap(i, j);
            let taxon = occurrences[i];
            if !seen[taxon] {
                seen[taxon] = true;
                covered += frequency[taxon];
                total += 1;
            }
            if covered + 1e-14 >= quorum {
                break;
            }
        }
    }
    (coverage, (total as f64 / trials as f64).into())
}

fn collection_quorum(
    collections: &[BTreeSet<String>],
    quorum: f64,
    trials: usize,
    random: &mut SplitMix64,
) -> (f64, Value) {
    let mut frequency = BTreeMap::new();
    for collection in collections {
        for name in collection {
            *frequency.entry(name).or_insert(0_usize) += 1;
        }
    }
    let largest = collections.iter().max_by_key(|set| set.len());
    let Some((&dominant, &dominant_count)) = frequency.iter().max_by_key(|(_, n)| **n) else {
        return (0.0, Value::Null);
    };
    let observations: usize = frequency.values().sum();
    let informative = observations - dominant_count;
    if collections.len() < 2 || informative == 0 {
        return (0.0, Value::Null);
    }
    let singletons = frequency
        .iter()
        .filter(|&(&name, &n)| {
            name != dominant && n == 1 && largest.is_none_or(|set| !set.contains(name))
        })
        .count();
    let coverage = 1.0 - singletons as f64 / informative as f64;
    if coverage < quorum {
        return (coverage, Value::Null);
    }
    let mut order: Vec<_> = (0..collections.len()).collect();
    let mut total = 0;
    for _ in 0..trials {
        let mut seen = BTreeSet::new();
        let mut shares = 0;
        for i in 0..order.len() {
            let j = i + (random.next() % (order.len() - i) as u64) as usize;
            order.swap(i, j);
            for name in &collections[order[i]] {
                if seen.insert(name) && name != dominant {
                    shares += frequency[name];
                }
            }
            if coverage * shares as f64 / informative as f64 + 1e-14 >= quorum {
                break;
            }
        }
        total += seen.len();
    }
    (coverage, (total as f64 / trials as f64).into())
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "paleobiogeography",
        &[
            "fossils",
            "plate_model",
            "layer",
            "assignments",
            "quorum",
            "trials",
            "sampling_unit",
            "seed",
        ],
    )?;
    let fossil = pack(installed, field(request, "fossils")?)?;
    let earth = pack(installed, field(request, "plate_model")?)?;
    let layer = fossil.layer(label(request, "layer")?)?;
    if layer.record_schema.as_deref() != Some(crate::packs::public_data::FOSSIL_SCHEMA) {
        return Err("Use a PBDB fossil collection layer.".into());
    }
    let Dataset::Vector(vector) = layer.dataset()? else {
        return Err("Use a collection point layer.".into());
    };
    let mut assignments = BTreeMap::new();
    for row in list(
        field(request, "assignments")?,
        "collection plate assignments",
        1,
        256,
    )? {
        fields(
            row,
            "collection assignment",
            &["collection_id", "plate_id", "source"],
        )?;
        let id = label(row, "collection_id")?;
        label(row, "source")?;
        let plate = count(row, "plate_id", 0, u32::MAX as usize)?;
        if assignments.insert(id, plate).is_some() {
            return Err(format!("Duplicate collection assignment {id}."));
        }
    }
    let q = bounded(request, "quorum", 0.01, 0.99)?;
    let collection_sampling = match request.get("sampling_unit") {
        None => false,
        Some(unit) if unit.text() == Some("collection") => true,
        Some(_) => {
            return Err(
                "Use collection sampling or omit sampling_unit for occurrence replay.".into(),
            );
        }
    };
    let trials = count(request, "trials", 1, 200)?;
    let mut random = SplitMix64(
        request
            .get("seed")
            .and_then(Value::u64)
            .ok_or("Provide a 64-bit seed.")?,
    );
    let chart = timescale::chart();
    let model = earth.reconstruction_model()?;
    let mut records = Vec::new();
    let mut stages = BTreeMap::<String, (f64, f64, BTreeMap<String, usize>)>::new();
    let mut collections_by_stage = BTreeMap::<String, Vec<BTreeSet<String>>>::new();
    let mut geography: [BTreeSet<String>; 6] = std::array::from_fn(|_| BTreeSet::new());
    let mut spans = BTreeMap::<String, [f64; 2]>::new();
    for feature in &vector.features {
        let properties = vector.properties(feature);
        let original = field(field(&properties, "attributes")?, "original")?;
        let id = label(original, "collection_id")?;
        let Some(plate) = assignments.remove(id) else {
            continue;
        };
        let Some((lon, lat)) = feature
            .parts
            .first()
            .and_then(|part| vector.coordinates(part).next())
        else {
            return Err(format!("Collection {id} lacks a geographic point."));
        };
        let age = field(original, "age_range")?;
        let (old, young) = (number(age, "older_ma")?, number(age, "younger_ma")?);
        let mid = (old + young) * 0.5;
        let points = [old, mid, young].map(|age| {
            Value::object([
                ("latitude", lat.into()),
                ("longitude", lon.into()),
                ("plate_id", (plate as f64).into()),
                ("age_ma", age.into()),
            ])
        });
        let reconstruction = model.reconstruct(
            &Value::object([
                ("format", crate::packs::plate_model::REQUEST_FORMAT.into()),
                ("points", Value::Array(points.to_vec())),
            ]),
            earth.content_pin()?,
        )?;
        let reconstructed = list(
            field(&reconstruction, "points")?,
            "reconstructed extent",
            3,
            3,
        )?;
        let latitude = |i: usize| {
            reconstructed[i]
                .get("reconstructed")?
                .get("latitude")?
                .number()
        };
        let age_drift = latitude(0)
            .zip(latitude(2))
            .map_or(Value::Null, |(a, b)| (a - b).abs().into());
        let timeframe = chart.report(Some(mid))?;
        let units = list(field(&timeframe, "context")?, "geologic intervals", 0, 500)?;
        let stage = units
            .iter()
            .find(|unit| unit.get("rank").and_then(Value::text) == Some("Age"));
        let occurrences = list(
            field(original, "source_occurrences")?,
            "source occurrences",
            1,
            5000,
        )?;
        let mut stage_collection = BTreeSet::new();
        for occurrence in occurrences {
            let Some(name) = occurrence
                .get("tna")
                .or_else(|| occurrence.get("nam"))
                .and_then(Value::text)
            else {
                continue;
            };
            let span = spans.entry(name.into()).or_insert([mid, mid]);
            span[0] = span[0].max(mid);
            span[1] = span[1].min(mid);
            if let Some(lat) = latitude(1) {
                geography[((lat + 90.0) / 30.0).floor().clamp(0.0, 5.0) as usize]
                    .insert(name.into());
            }
            if let Some(stage) = stage {
                if collection_sampling {
                    stage_collection.insert(name.to_owned());
                }
                let bounds = (
                    number(field(stage, "older")?, "age_ma")?,
                    number(field(stage, "younger")?, "age_ma")?,
                );
                *stages
                    .entry(label(stage, "name")?.into())
                    .or_insert_with(|| (bounds.0, bounds.1, BTreeMap::new()))
                    .2
                    .entry(name.into())
                    .or_default() += 1;
            }
        }
        if collection_sampling && let Some(stage) = stage {
            collections_by_stage
                .entry(label(stage, "name")?.to_owned())
                .or_default()
                .push(stage_collection);
        }
        records.push(Value::object([
            ("collection_id", id.into()),
            ("source_occurrences", Value::Array(occurrences.to_vec())),
            (
                "older_midpoint_younger_reconstructions",
                Value::Array(reconstructed.to_vec()),
            ),
            ("paleolatitude_drift_across_endpoints_deg", age_drift),
            (
                "ics_stage_at_midpoint",
                stage.cloned().unwrap_or(Value::Null),
            ),
        ]));
    }
    if let Some((id, _)) = assignments.first_key_value() {
        return Err(format!(
            "Pinned pack has no collection {id} in the selected layer."
        ));
    }
    let mut bins: Vec<_> = stages.into_iter().collect();
    bins.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    let diversity = bins
        .into_iter()
        .map(|(stage, (old, young, counts))| {
            let (g, sqs) = if collection_sampling {
                collection_quorum(
                    &collections_by_stage[stage.as_str()],
                    q,
                    trials,
                    &mut random,
                )
            } else {
                subsample(&counts, q, trials, &mut random)
            };
            let (mut beginning, mut ending, mut across) = (0.0, 0.0, 0.0);
            for [first, last] in spans.values().copied() {
                let older = first > old && last <= old;
                let younger = first > young && last <= young;
                beginning += f64::from(older);
                ending += f64::from(younger);
                across += f64::from(older && younger);
            }
            let rate = |denominator: f64| {
                if across > 0.0 && denominator > 0.0 {
                    (-ln(across / denominator) / (old - young)).into()
                } else {
                    Value::Null
                }
            };
            let mut result = vec![
                ("stage", stage.into()),
                ("older_ma", old.into()),
                ("younger_ma", young.into()),
                ("observed_taxon_richness", (counts.len() as f64).into()),
                ("goods_u", g.into()),
                ("per_capita_origination_myr_inverse", rate(ending)),
                ("per_capita_extinction_myr_inverse", rate(beginning)),
            ];
            result.push((
                if collection_sampling {
                    "collection_quorum_expected_richness"
                } else {
                    "occurrence_quorum_expected_richness"
                },
                sqs,
            ));
            Value::object(result)
        })
        .collect();
    Ok(receipt(FORMAT, request, Value::object([
        ("fossil_layer_sha256",layer.digest()?.into()),("collections",Value::Array(records)),
        ("ics_stage_diversity",Value::Array(diversity)),
        ("latitude_band_width_deg",30.0.into()),
        ("signed_latitude_band_richness",Value::Array(geography.into_iter().map(|names| (names.len() as f64).into()).collect())),
        ("scope",if collection_sampling {
            "Midpoint stage attribution. Quorum draws whole collections. Coverage uses collection singletons, excludes the dominant taxon and exempts singletons in the richest collection. Boundary crosser rates reflect the selected sample."
        } else {
            "Midpoint stage attribution and observed taxon names. Resampling uses occurrence frequencies with singleton coverage set to zero. Boundary crosser rates reflect ranges in the selected sample. Null rates mark absent through-ranging taxa."
        }.into()),
        ("reference","https://doi.org/10.1111/j.1475-4983.2010.01011.x".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_collection_quorum_matches_three_first_draws() {
        let collections = [["a", "b"].as_slice(), &["a", "c"], &["a", "b", "c"]]
            .map(|taxa| taxa.iter().map(|name| (*name).to_owned()).collect());
        let mut seed = SplitMix64(712);
        let (coverage, richness) = collection_quorum(&collections, 0.5, 8192, &mut seed);
        assert_eq!(coverage, 1.0);
        // The three equally likely first collections already reach the quorum.
        assert!((richness.number().unwrap() - 7.0 / 3.0).abs() < 0.02);
        assert!(matches!(
            collection_quorum(&collections[..1], 0.5, 10, &mut seed).1,
            Value::Null
        ));
    }
}
