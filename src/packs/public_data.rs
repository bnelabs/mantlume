//! Bounded, reproducible access to selected publisher data levels.

mod discipline;

pub(crate) use discipline::FOSSIL_SCHEMA;

#[cfg(target_os = "macos")]
pub(crate) use discipline::{
    Coverage, EARTHQUAKE_SCHEMA, ENGINEERING_SCHEMA, FAULT_SCHEMA, KINNAIRDY_SECTION, MAP_SCHEMA,
    ROCK_SCHEMA,
};

use super::{
    MIB, Pack, geochronology, point_import::PointFile, read_at_most, sha256, valid_coordinate,
};
use crate::json::{self, Value};
use discipline::{Discipline, EarthResponse};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const GA_SERVICE: &str = "https://services.ga.gov.au/gis/geochronology-isotopes/ows";
const GA_SOURCE: &str = "https://www.ga.gov.au/scientific-topics/disciplines/geochronology";
const PDS_SEARCH: &str = "https://pds.nasa.gov/api/search/1/products";
pub(crate) const MAX_RESPONSE_BYTES: u64 = 8 * MIB;
pub(super) const RESPONSE_FILE: &str = "publisher-response.json";
pub(super) const TABLE_FILE: &str = "publisher-response.csv";
pub(crate) const INGEST_SOURCE_FILE: &str = "ingest-source.bin";
const MAX_RECORDS: usize = 250;

pub(crate) const AUSTRALIA: &[(&str, &str)] = &[
    ("all", "Australia · all states and territories"),
    ("ACT", "Australian Capital Territory"),
    ("NSW", "New South Wales"),
    ("NT", "Northern Territory"),
    ("QLD", "Queensland"),
    ("SA", "South Australia"),
    ("TAS", "Tasmania"),
    ("VIC", "Victoria"),
    ("WA", "Western Australia"),
];

#[derive(Clone, Copy)]
enum Provider {
    Australia {
        layer: &'static str,
        key: &'static str,
    },
    Pds {
        parent: &'static str,
        class: &'static str,
    },
    Earth(Discipline),
}

pub(crate) struct Product {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) database: &'static str,
    pub(crate) description: &'static str,
    pub(crate) citation_url: &'static str,
    provider: Provider,
}

pub(crate) const PRODUCTS: &[Product] = &[
    Product {
        id: "au-interpreted-ages",
        name: "Australia · interpreted specimen ages",
        database: "geoscience-australia",
        description: "Dated samples with age and confidence, geological event, dating method, laboratory, unit, coordinates and publication.",
        citation_url: GA_SOURCE,
        provider: Provider::Australia {
            layer: "interpreted_age_samples_all_geochronology",
            key: "AGE_NO",
        },
    },
    Product {
        id: "au-luhf-summary",
        name: "Australia · Lu–Hf specimen summaries",
        database: "geoscience-australia",
        description: "Grouped hafnium results by sample with reported medians, published model ages, location and citation.",
        citation_url: GA_SOURCE,
        provider: Provider::Australia {
            layer: "isotopes_hf",
            key: "HF_ID",
        },
    },
    Product {
        id: "au-luhf-spot",
        name: "Australia · Lu–Hf individual analyses",
        database: "geoscience-australia",
        description: "Individual analytical records including measured isotope ratios, uncertainties, instrument, standards, model assumptions and citations.",
        citation_url: GA_SOURCE,
        provider: Provider::Australia {
            layer: "isotopes_hf_all",
            key: "HF_ALL_ID",
        },
    },
    Product {
        id: "pds-supercam-collections",
        name: "Mars · Perseverance SuperCam collections",
        database: "nasa-pds",
        description: "Collection-level records, release versions, archive labels, citations and inventory links.",
        citation_url: "https://doi.org/10.17189/1522646",
        provider: Provider::Pds {
            parent: "mars2020_supercam",
            class: "Product_Collection",
        },
    },
    Product {
        id: "pds-supercam-spectra",
        name: "Mars · Perseverance SuperCam calibrated spectra",
        database: "nasa-pds",
        description: "Individual observational products with instrument, acquisition time, processing level, PDS4 label and data links when indexed.",
        citation_url: "https://doi.org/10.17189/1522646",
        provider: Provider::Pds {
            parent: "mars2020_supercam:data_calibrated_spectra",
            class: "Product_Observational",
        },
    },
    Product {
        id: "pds-diviner-collections",
        name: "Moon · LRO Diviner calibrated radiance collections",
        database: "nasa-pds",
        description: "Lunar orbital radiometry collection records, release versions, calibration documentation and inventory links.",
        citation_url: "https://pds-geosciences.wustl.edu/missions/lro/diviner.htm",
        provider: Provider::Pds {
            parent: "lro_diviner_calibrated",
            class: "Product_Collection",
        },
    },
    Product {
        id: "macrostrat-map",
        name: "Macrostrat · mapped strata",
        database: "macrostrat",
        description: "Survey polygons at an Earth coordinate, with original citations, compilation age bounds and map scales where documented.",
        citation_url: discipline::MACROSTRAT_DOCS,
        provider: Provider::Earth(Discipline::Map),
    },
    Product {
        id: "macrostrat-columns",
        name: "Macrostrat · stratigraphic columns",
        database: "macrostrat",
        description: "Regional columns, source references, age limits, thickness and grouped lithologies.",
        citation_url: discipline::MACROSTRAT_DOCS,
        provider: Provider::Earth(Discipline::Columns),
    },
    Product {
        id: "macrostrat-map-sources",
        name: "Macrostrat · original map sources",
        database: "macrostrat",
        description: "Look up the original survey, authors, year, catalog link and Macrostrat scale category by source ID.",
        citation_url: discipline::MACROSTRAT_DOCS,
        provider: Provider::Earth(Discipline::MapSources),
    },
    Product {
        id: "pbdb-fossil-collections",
        name: "PBDB · fossil collections",
        database: "paleobiology-database",
        description: "Fossil occurrences grouped at collection coordinates with taxa, formations, age bounds, locality precision and cited references.",
        citation_url: discipline::PBDB_DOCS,
        provider: Provider::Earth(Discipline::Fossils),
    },
    Product {
        id: "bgs-boreholes",
        name: "BGS · onshore borehole index",
        database: "bgs-geology",
        description: "Borehole references, reported lengths, location precision, scan availability and original logs where listed.",
        citation_url: discipline::BGS_DOCS,
        provider: Provider::Earth(Discipline::Boreholes),
    },
    Product {
        id: "usgs-quaternary-faults",
        name: "USGS · Quaternary fault traces",
        database: "usgs-qfaults",
        description: "Present-day trace geometry with section IDs, mapping method and certainty, activity-age class and source scale.",
        citation_url: discipline::USGS_FAULTS,
        provider: Provider::Earth(Discipline::Faults),
    },
    Product {
        id: "usgs-earthquakes",
        name: "USGS · global seismicity (FDSN)",
        database: "usgs-earthquakes",
        description: "Catalogued earthquake hypocenters (M >= 3.0) with magnitudes, depths, event IDs and origin metadata.",
        citation_url: discipline::USGS_QUAKES_DOCS,
        provider: Provider::Earth(Discipline::Earthquakes),
    },
    Product {
        id: "bgs-rock-specimens",
        name: "BGS · rock specimens and thin sections",
        database: "bgs-geology",
        description: "Georeferenced rock specimens with original location precision and linked BRITROCKS thin-section records.",
        citation_url: discipline::BGS_ROCKS,
        provider: Provider::Earth(Discipline::RockSpecimens),
    },
    Product {
        id: "bgs-engineering-bedrock",
        name: "BGS · regional engineering bedrock",
        database: "bgs-geology",
        description: "Generalized 1:1,000,000 bedrock engineering units. Use the borehole log and site observations for site properties.",
        citation_url: discipline::BGS_ENGINEERING,
        provider: Provider::Earth(Discipline::Engineering),
    },
];

pub(crate) fn product(id: &str) -> Result<&'static Product, String> {
    PRODUCTS
        .iter()
        .find(|product| product.id == id)
        .ok_or_else(|| format!("Unknown public product {id}. Run palikoi atlas sources."))
}

impl Product {
    pub(crate) fn is_atlas_layer(&self) -> bool {
        match self.provider {
            Provider::Earth(source) => source.kind().is_some(),
            _ => self.is_australian(),
        }
    }

    pub(crate) fn is_australian(&self) -> bool {
        matches!(self.provider, Provider::Australia { .. })
    }

    pub(crate) fn supports_offset(&self) -> bool {
        self.is_australian()
            || matches!(self.provider, Provider::Earth(source) if source.bounded_page())
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn coverage(&self) -> Option<Coverage> {
        match self.provider {
            Provider::Earth(source) => Some(source.coverage()),
            _ => None,
        }
    }

    pub(crate) fn default_count(&self) -> usize {
        match self.provider {
            Provider::Earth(source) => source.coverage().count,
            _ => 25,
        }
    }

    pub(crate) fn metadata(&self) -> Value {
        let output = match self.provider {
            Provider::Earth(source) => match source.kind() {
                Some(super::Kind::Areas) => "offline atlas polygon layer",
                Some(super::Kind::Lines) => "offline atlas line layer",
                Some(super::Kind::Points) => "offline atlas point layer",
                _ => "publisher metadata JSON",
            },
            Provider::Australia { .. } => "offline atlas point layer",
            Provider::Pds { .. } => "PDS4 registry metadata",
        };
        let mut fields = BTreeMap::from([
            ("id", self.id.into()),
            ("name", self.name.into()),
            ("description", self.description.into()),
            ("source_url", self.citation_url.into()),
            ("output", output.into()),
            ("maximum_records_per_request", (MAX_RECORDS as f64).into()),
            ("supports_offset", Value::Bool(self.supports_offset())),
            (
                "regions",
                Value::Array(if self.is_australian() {
                    AUSTRALIA
                        .iter()
                        .map(|(id, name)| {
                            Value::object([("id", (*id).into()), ("name", (*name).into())])
                        })
                        .collect()
                } else {
                    Vec::new()
                }),
            ),
        ]);
        if let Provider::Earth(source) = self.provider {
            let coverage = source.coverage();
            fields.insert("default_region", coverage.region.into());
            fields.insert("default_region_name", coverage.name.into());
            fields.insert("region_format", coverage.prompt.into());
            fields.insert("default_count", (coverage.count as f64).into());
        }
        Value::object(fields)
    }

    pub(crate) fn query(
        &self,
        region: &str,
        count: usize,
        offset: usize,
    ) -> Result<String, String> {
        if !(1..=MAX_RECORDS).contains(&count) {
            return Err(format!(
                "Choose between 1 and {MAX_RECORDS} records per request."
            ));
        }
        match self.provider {
            Provider::Australia { layer, key } => {
                let region = AUSTRALIA
                    .iter()
                    .find(|(id, _)| *id == region)
                    .map(|(id, _)| *id)
                    .ok_or("Choose an Australian state or territory, or all.")?;
                if offset > 100_000 {
                    return Err(
                        "The starting record must be within the first 100,001 results.".into(),
                    );
                }
                let mut filter = "COUNTRY%3D%27AUS%27".to_owned();
                if region != "all" {
                    filter.push_str(&format!("%20AND%20STATE%3D%27{region}%27"));
                }
                Ok(format!(
                    "{GA_SERVICE}?service=WFS&version=2.0.0&request=GetFeature&outputFormat=application%2Fjson&count={count}&startIndex={offset}&srsName=EPSG%3A4326&typeNames=isotope%3A{layer}&CQL_FILTER={filter}&sortBy={key}"
                ))
            }
            Provider::Pds { parent, .. } if region == "all" && offset == 0 => Ok(format!(
                "{PDS_SEARCH}/urn:nasa:pds:{parent}/members?limit={count}"
            )),
            Provider::Pds { .. } => Err(
                "The PDS presets use the listed mission and the registry's first results.".into(),
            ),
            Provider::Earth(source) => source.query(region, count, offset),
        }
    }

    fn records<'a>(&self, payload: &'a Value) -> Option<&'a [Value]> {
        match self.provider {
            Provider::Australia { .. } => array(payload.get("features")),
            Provider::Pds { .. } => array(payload.get("data")),
            Provider::Earth(source) => source.rows(payload),
        }
    }
}

pub(crate) struct Response {
    pub(crate) product: &'static Product,
    pub(crate) digest: String,
    raw: Vec<u8>,
    payload: Value,
    matched: Option<usize>,
    earth: Option<EarthResponse>,
}

impl Response {
    pub(crate) fn read(product: &'static Product, path: &Path) -> Result<Self, String> {
        Self::parse(product, read_at_most(path, MAX_RESPONSE_BYTES)?)
    }

    pub(crate) fn parse(product: &'static Product, raw: Vec<u8>) -> Result<Self, String> {
        if raw.len() as u64 > MAX_RESPONSE_BYTES {
            return Err("The response exceeds 8 MiB. Request fewer records.".into());
        }
        let payload = json::parse(
            std::str::from_utf8(&raw).map_err(|_| "Expected a UTF-8 publisher response.")?,
        )
        .map_err(|error| format!("Invalid publisher JSON: {error}"))?;
        let matched = match product.provider {
            Provider::Australia { .. } => {
                if payload.get("type").and_then(Value::text) != Some("FeatureCollection")
                    || payload
                        .get("crs")
                        .and_then(|v| v.get("properties"))
                        .and_then(|v| v.get("name"))
                        .and_then(Value::text)
                        != Some("urn:ogc:def:crs:EPSG::4326")
                {
                    return Err("Use the Geoscience Australia WFS GeoJSON in EPSG:4326.".into());
                }
                payload.get("numberMatched")
            }
            Provider::Pds { .. } => payload.get("summary").and_then(|v| v.get("hits")),
            Provider::Earth(source) => source.matched(&payload),
        };
        let Some(records) = product.records(&payload) else {
            return Err("The publisher response has no record list.".into());
        };
        if records.len() > MAX_RECORDS {
            return Err(format!(
                "Request at most {MAX_RECORDS} records in one response."
            ));
        }
        let earth = if let Provider::Earth(source) = product.provider {
            Some(source.prepare(&payload, records)?)
        } else {
            Self::verify_legacy_records(product, records)?;
            None
        };
        let matched = matched
            .and_then(Value::number)
            .filter(|n| n.fract() == 0.0 && (*n >= records.len() as f64) && *n <= 1e12)
            .map(|n| n as usize);
        let digest = sha256::hex(&raw);
        Ok(Self {
            product,
            digest,
            raw,
            payload,
            matched,
            earth,
        })
    }

    fn verify_legacy_records(product: &Product, records: &[Value]) -> Result<(), String> {
        let mut ids = HashSet::with_capacity(records.len());
        for row in records {
            let id = required_text(row, "id")?;
            if !ids.insert(id) {
                return Err(format!("Duplicate publisher record {id}."));
            }
            match product.provider {
                Provider::Australia { layer, key } => {
                    if !id.strip_prefix(layer).is_some_and(|s| s.starts_with('.'))
                        || !row
                            .get("properties")
                            .and_then(|v| v.get(key))
                            .is_some_and(|id| id.number().is_some() || id.exact_integer().is_some())
                    {
                        return Err(format!(
                            "Record {id} belongs to a different Australian data level."
                        ));
                    }
                    point(row)?;
                }
                Provider::Pds { parent, class } => {
                    if !id
                        .strip_prefix("urn:nasa:pds:")
                        .and_then(|s| s.strip_prefix(parent))
                        .is_some_and(|s| s.starts_with(':') && !s.starts_with("::"))
                        || row.get("type").and_then(Value::text) != Some(class)
                    {
                        return Err(format!(
                            "Record {id} belongs to a different PDS data level."
                        ));
                    }
                }
                Provider::Earth(_) => unreachable!("Earth records have their own verifier"),
            }
        }
        Ok(())
    }

    pub(crate) fn records(&self) -> &[Value] {
        self.product
            .records(&self.payload)
            .expect("validated publisher record list")
    }

    pub(crate) fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub(crate) fn metadata(&self) -> Value {
        let mut fields = BTreeMap::from([
            ("product", self.product.metadata()),
            ("records_returned", (self.records().len() as f64).into()),
            (
                "records_matched",
                self.matched.map_or(Value::Null, |n| (n as f64).into()),
            ),
            (
                "publisher_timestamp",
                self.payload
                    .get("timeStamp")
                    .or_else(|| self.payload.get("access_time"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            ("response_sha256", self.digest.as_str().into()),
        ]);
        if let Some(earth) = &self.earth {
            fields.insert("license", earth.license.as_str().into());
            if self.product.is_atlas_layer() {
                fields.insert("atlas_features", (earth.features.len() as f64).into());
            }
            if EarthResponse::more_pages(&self.payload) {
                fields.insert("publisher_has_more", Value::Bool(true));
            }
        }
        Value::object(fields)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn coordinate(&self, index: usize, region: Option<&str>) -> Option<(f64, f64)> {
        if let Provider::Earth(source) = self.product.provider {
            let feature = self.earth.as_ref()?.features.get(index)?;
            return region
                .and_then(|region| source.query_coordinate(region))
                .or_else(|| feature.coordinate());
        }
        point(self.records().get(index)?).ok()
    }

    pub(crate) fn matches_query(&self, region: &str, limit: usize) -> Result<(), String> {
        if (self.product.supports_offset() || matches!(self.product.provider, Provider::Pds { .. }))
            && self.records().len() > limit
        {
            return Err("The publisher returned more records than requested.".into());
        }
        if self.product.is_australian()
            && self.records().iter().any(|row| {
                let attrs = row.get("properties");
                attrs.and_then(|v| v.get("COUNTRY")).and_then(Value::text) != Some("AUS")
                    || (region != "all"
                        && attrs.and_then(|v| v.get("STATE")).and_then(Value::text) != Some(region))
            })
        {
            return Err(
                "The publisher returned records outside the selected Australian region.".into(),
            );
        }
        match self.product.provider {
            Provider::Earth(source) => source.matches_region(region, self.records()),
            _ => Ok(()),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn item_count(&self) -> usize {
        self.earth
            .as_ref()
            .filter(|_| self.product.is_atlas_layer())
            .map_or(self.records().len(), |earth| earth.features.len())
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn earth_record(&self, index: usize) -> Option<&Value> {
        self.earth
            .as_ref()?
            .features
            .get(index)
            .map(|feature| &feature.attributes)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn metadata_label(&self, index: usize) -> Option<String> {
        match self.product.provider {
            Provider::Earth(source) if source.kind().is_none() => {
                Some(source.metadata_label(self.records().get(index)?))
            }
            _ => None,
        }
    }

    pub(crate) fn to_pack(
        &self,
        destination: &Path,
        id: &str,
        selected: Option<usize>,
        query_url: Option<&str>,
    ) -> Result<Pack, String> {
        if let Provider::Earth(source) = self.product.provider {
            return source.to_pack(self, destination, id, selected, query_url);
        }
        let Provider::Australia { layer, key } = self.product.provider else {
            return Err("PDS registry metadata has its own product coordinates and units. Save the response as JSON.".into());
        };
        let rows = match selected {
            Some(index) => self
                .records()
                .get(index)
                .map(std::slice::from_ref)
                .ok_or("Select a returned record.")?,
            None => self.records(),
        };
        if rows.is_empty() {
            return Err("There are no points to save in this response.".into());
        }
        let source_product = format!("{layer} · SHA-256 {}", self.digest);
        let mut points = PointFile::new();
        for row in rows {
            let (lat, lon) = point(row)?;
            points.push(lat, lon, &australian_attributes(row, key, query_url)?);
        }
        let dated = key == "AGE_NO";
        let mut fields = BTreeMap::from([
            ("id", self.product.id.into()),
            ("title", self.product.name.into()),
            ("file", "records.mlv".into()),
            ("kind", "points".into()),
            (
                "source",
                "Geoscience Australia (2021) · Geochronology and Isotopes Web Service".into(),
            ),
            ("source_url", self.product.citation_url.into()),
            ("source_product", source_product.into()),
            (
                "source_crs",
                "Provider WFS reprojection to WGS84 · EPSG:4326".into(),
            ),
            (
                "license",
                "Geoscience Australia service and underlying publications. See source for terms."
                    .into(),
            ),
            (
                "coverage",
                format!("{} selected publisher records", rows.len()).into(),
            ),
            (
                "scale",
                if dated {
                    "Specimen ages · Ma"
                } else {
                    "Sample locations · isotope attributes"
                }
                .into(),
            ),
            ("description", self.product.description.into()),
            ("default_enabled", Value::Bool(true)),
        ]);
        if dated {
            fields.insert("record_schema", geochronology::EXCHANGE_FORMAT.into());
        }
        points.save(destination, id, self.product.name, Value::object(fields))
    }
}

fn array(value: Option<&Value>) -> Option<&[Value]> {
    match value {
        Some(Value::Array(rows)) => Some(rows),
        _ => None,
    }
}

pub(super) struct PublisherResponse {
    metadata: Value,
    declared_path: std::path::PathBuf,
    path: std::path::PathBuf,
    stamp: super::FileStamp,
    limit: u64,
    digest: String,
}

impl PublisherResponse {
    pub(super) fn open(
        folder: &Path,
        response: &Value,
        total_bytes: &mut u64,
    ) -> Result<Self, String> {
        let name = required_text(response, "file")?;
        let digest = required_text(response, "sha256")?;
        let limit = match name {
            RESPONSE_FILE => MAX_RESPONSE_BYTES,
            TABLE_FILE => super::georoc::MAX_SOURCE_BYTES,
            INGEST_SOURCE_FILE => crate::ingest::SOURCE_LIMIT,
            _ => return Err("Expected a supported publisher response filename.".into()),
        };
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("The original publisher response requires a SHA-256 digest.".into());
        }
        let declared_path = folder.join(name);
        let path = std::fs::canonicalize(&declared_path)
            .map_err(|error| format!("Original publisher response: {error}"))?;
        if path.parent() != Some(folder) {
            return Err("Keep the original publisher response inside the pack folder.".into());
        }
        let stamp = super::FileStamp::read(&path, limit)?;
        stamp.add_to_pack(total_bytes)?;
        Ok(Self {
            metadata: response.clone(),
            declared_path,
            path,
            stamp,
            limit,
            digest: digest.into(),
        })
    }

    pub(super) fn metadata(&self) -> &Value {
        &self.metadata
    }

    pub(super) fn is_current(&self) -> bool {
        std::fs::canonicalize(&self.declared_path).is_ok_and(|path| path == self.path)
            && self.stamp.matches(&self.path, self.limit)
    }

    pub(super) fn verify(&self) -> Result<&Value, String> {
        if !self.is_current() {
            return Err(
                "The original publisher response changed. Reopen the pack and retry.".into(),
            );
        }
        let bytes = super::read_stamped_file(&self.path, &self.stamp, self.limit)?;
        if sha256::hex(&bytes) != self.digest {
            return Err("The original publisher response SHA-256 does not match the pack.".into());
        }
        Ok(&self.metadata)
    }
}

fn required_text<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    value
        .get(field)
        .and_then(Value::text)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("Publisher record is missing {field}."))
}

fn point(row: &Value) -> Result<(f64, f64), String> {
    let geometry = row
        .get("geometry")
        .filter(|v| v.get("type").and_then(Value::text) == Some("Point"))
        .ok_or("Expected one GeoJSON Point per Geoscience Australia record.")?;
    let Some(Value::Array(coordinates)) = geometry.get("coordinates") else {
        return Err("Missing point coordinates.".into());
    };
    let [Value::Number(lon), Value::Number(lat)] = coordinates.as_slice() else {
        return Err("Expected two horizontal coordinates in longitude, latitude order.".into());
    };
    if !valid_coordinate(*lat, *lon) {
        return Err("Point is outside the valid WGS84 coordinate range.".into());
    }
    Ok((*lat, *lon))
}

fn australian_attributes(row: &Value, key: &str, query: Option<&str>) -> Result<Value, String> {
    let source = row
        .get("properties")
        .ok_or("Missing original record fields.")?;
    let id = required_text(row, "id")?;
    let text = |key| {
        source
            .get(key)
            .and_then(Value::text)
            .filter(|s| !s.trim().is_empty())
    };
    let sample = text("SAMPLE_ID").unwrap_or(id);
    let mut original = BTreeMap::from([
        ("sample_id".into(), sample.into()),
        ("analysis_id".into(), id.into()),
        ("source_feature".into(), row.clone()),
    ]);
    if let Some(url) = query {
        original.insert("query_url".into(), url.into());
    }
    for (field, normalized) in [
        ("ELEV_M_AHD", "elevation_m"),
        ("BOREHOLE_TOP_DEPTH_M", "borehole_top_depth_m"),
        ("BOREHOLE_BASE_DEPTH_M", "borehole_base_depth_m"),
        ("ACCURACY_M", "horizontal_accuracy_m"),
    ] {
        if let Some(n) = source.get(field).and_then(Value::number) {
            original.insert(normalized.into(), n.into());
        }
    }
    if original.contains_key("elevation_m") {
        original.insert(
            "vertical_datum".into(),
            "Australian Height Datum (AHD)".into(),
        );
    }
    let (ref_field, link_field) = match key {
        "AGE_NO" => ("AGE_REF", "AGE_PUBLICATION_LINKS"),
        "HF_ID" => ("HF_O_REF", "HF_O_PUBLICATION_LINKS"),
        _ => ("HF_REF", "HF_PUBLICATION_LINKS"),
    };
    if let Some(citation) = text(ref_field) {
        original.insert("citation".into(), citation.into());
    }
    if let Some(url) = text(link_field)
        .filter(|s| s.starts_with("https://") && !s.chars().any(char::is_whitespace))
    {
        original.insert("citation_url".into(), url.into());
    }
    if key == "AGE_NO" {
        let age = source
            .get("AGE_MA")
            .and_then(Value::number)
            .ok_or_else(|| format!("Record {id} has no numeric interpreted age."))?;
        original.insert("age_ma".into(), age.into());
        original.insert(
            "method".into(),
            text("ISOTOPIC_SYSTEM")
                .unwrap_or("Unspecified isotope system")
                .into(),
        );
        original.insert(
            "material".into(),
            text("MINERAL")
                .or_else(|| text("MATERIAL_TYPE"))
                .unwrap_or("Unspecified material")
                .into(),
        );
        if let Some(error) = source
            .get("AGE_MA_UNCERTAINTY")
            .and_then(Value::number)
            .filter(|e| *e >= 0.0)
        {
            original.insert("reported_uncertainty_ma".into(), error.into());
            match text("AGE_CONFIDENCE_LEVEL") {
                Some("1 standard deviation") => {
                    original.insert("uncertainty_2sigma_ma".into(), (error * 2.).into());
                }
                Some("2 standard deviation") => {
                    original.insert("uncertainty_2sigma_ma".into(), error.into());
                }
                _ => {}
            }
        }
    }
    Ok(Value::object([
        ("label", sample.into()),
        ("code", id.into()),
        ("original", Value::Object(original)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_confidence_and_units_survive_a_provider_import() {
        let age = product("au-interpreted-ages").unwrap();
        let url = age.query("WA", 25, 50).unwrap();
        assert!(url.contains("count=25&startIndex=50"));
        assert!(url.contains("COUNTRY%3D%27AUS%27%20AND%20STATE%3D%27WA%27"));
        assert!(age.query("AU or 1=1", 25, 0).is_err());
        assert!(age.query("all", 251, 0).is_err());
        let raw = r#"{
          "type":"FeatureCollection","crs":{"properties":{"name":"urn:ogc:def:crs:EPSG::4326"}},
          "numberMatched":50,"features":[
            {"id":"interpreted_age_samples_all_geochronology.1",
             "geometry":{"type":"Point","coordinates":[116.1,-34.5]},
             "properties":{"AGE_NO":1,"AGE_MA":3000,"AGE_MA_UNCERTAINTY":11,
               "AGE_CONFIDENCE_LEVEL":"1 standard deviation","ELEV_M_AHD":55,"COUNTRY":"AUS","STATE":"WA"}},
            {"id":"interpreted_age_samples_all_geochronology.2",
             "geometry":{"type":"Point","coordinates":[117,-30]},
             "properties":{"AGE_NO":2,"AGE_MA":1800,"AGE_MA_UNCERTAINTY":2,
               "AGE_CONFIDENCE_LEVEL":"95% confidence","COUNTRY":"AUS","STATE":"WA"}}
          ]}"#;
        let response = Response::parse(age, raw.as_bytes().to_vec()).unwrap();
        let first = australian_attributes(&response.records()[0], "AGE_NO", Some(&url)).unwrap();
        let original = first.get("original").unwrap();
        assert_eq!(
            original
                .get("uncertainty_2sigma_ma")
                .and_then(Value::number),
            Some(22.)
        );
        assert_eq!(
            original.get("elevation_m").and_then(Value::number),
            Some(55.)
        );
        assert_eq!(
            original.get("source_feature").unwrap().encode(),
            response.records()[0].encode()
        );
        let second = australian_attributes(&response.records()[1], "AGE_NO", None).unwrap();
        let original = second.get("original").unwrap();
        assert_eq!(
            original
                .get("reported_uncertainty_ma")
                .and_then(Value::number),
            Some(2.)
        );
        assert!(original.get("uncertainty_2sigma_ma").is_none());
        let other = product("au-luhf-spot").unwrap();
        assert!(Response::parse(other, raw.as_bytes().to_vec()).is_err());
    }

    #[test]
    fn pds_collection_and_observation_levels_are_distinct() {
        let collections = product("pds-supercam-collections").unwrap();
        let spectra = product("pds-supercam-spectra").unwrap();
        assert!(spectra.query("WA", 4, 0).is_err());
        let raw = br#"{"summary":{"hits":12},"data":[{"id":"urn:nasa:pds:mars2020_supercam:data_calibrated_spectra::16.0","type":"Product_Collection"}]}"#;
        let response = Response::parse(collections, raw.to_vec()).unwrap();
        assert_eq!(response.raw(), raw);
        assert_eq!(response.matched, Some(12));
        assert!(Response::parse(spectra, raw.to_vec()).is_err());
    }

    #[test]
    fn usgs_earthquakes_fdsn_geojson_builds_verified_atlas_pack() {
        let quakes = product("usgs-earthquakes").unwrap();
        let url = quakes.query("26.0,35.5,45.0,42.5", 10, 0).unwrap();
        assert!(url.contains("minlongitude=26&maxlongitude=45"));
        assert!(url.contains("minlatitude=35.5&maxlatitude=42.5"));
        let page2 = quakes.query("26.0,35.5,45.0,42.5", 10, 10).unwrap();
        assert!(page2.contains("&offset=11"));
        let raw = br#"{
          "type":"FeatureCollection",
          "metadata":{"count":2},
          "features":[
            {
              "type":"Feature",
              "id":"us6000anatolia1",
              "geometry":{"type":"Point","coordinates":[37.014,37.226,10.0]},
              "properties":{"mag":5.4,"magType":"mww","place":"Central Turkiye","time":1735689600000,"url":"https://earthquake.usgs.gov/earthquakes/eventpage/us6000anatolia1"}
            },
            {
              "type":"Feature",
              "id":"us6000aegean2",
              "geometry":{"type":"Point","coordinates":[27.142,38.419,12.5]},
              "properties":{"mag":4.2,"magType":"mb","place":"Izmir region, Turkiye","time":1735686000000}
            }
          ]
        }"#;
        let response = Response::parse(quakes, raw.to_vec()).unwrap();
        response.matches_query("26.0,35.5,45.0,42.5", 10).unwrap();
        assert_eq!(response.matched, Some(2));
        assert_eq!(response.records().len(), 2);
        let dir = std::env::temp_dir().join(format!("palikoi-quakes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pack = response
            .to_pack(&dir, "usgs-quakes-test", None, Some(&url))
            .unwrap();
        assert_eq!(pack.layers.len(), 1);
        assert_eq!(
            pack.layers[0].record_schema.as_deref(),
            Some(discipline::EARTHQUAKE_SCHEMA)
        );
        Pack::open(&dir).unwrap().verify().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
