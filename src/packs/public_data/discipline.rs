use super::{Response, array, required_text};
use crate::json::Value;
use crate::packs::{Extent, Kind, Pack, point_import::VectorFile, subsurface, valid_coordinate};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub(super) const MACROSTRAT_DOCS: &str = "https://macrostrat.org/docs/data-services";
const MACROSTRAT_API: &str = "https://macrostrat.org/api/v2";
const GRAND_CANYON_SURVEY: &str = "https://doi.org/10.3133/i2688";
pub(super) const PBDB_DOCS: &str = "https://doi.org/10.1017/PAB.2015.39";
const PBDB_API: &str = "https://paleobiodb.org/data1.2";
pub(super) const BGS_DOCS: &str = "https://www.bgs.ac.uk/datasets/boreholes-index/";
const BGS_API: &str = "https://ogcapi.bgs.ac.uk/collections/onshoreboreholeindex/items";
const BGS_LICENSE: &str = "Open Government Licence · Contains British Geological Survey materials © UKRI 2026; contains OS data © Crown copyright";
pub(super) const BGS_ROCKS: &str =
    "https://map.bgs.ac.uk/arcgis/rest/services/GeoIndex_Onshore/collections/MapServer/0";
pub(super) const BGS_ENGINEERING: &str =
    "https://map.bgs.ac.uk/arcgis/rest/services/GeoIndex_Onshore/engineering_geology/MapServer/3";
pub(super) const USGS_FAULTS: &str = "https://services.arcgis.com/v01gqwM5QqNysAAi/ArcGIS/rest/services/USGS_Quaternary_Fault_and_Fold_Database/FeatureServer/5";
const BRITROCKS: &str = "https://webapps.bgs.ac.uk/data/britrocks/britrocks.cfc?method=viewSamples";
pub(crate) const KINNAIRDY_SECTION: &str =
    "https://webapps.bgs.ac.uk/data/britrocks/britrocks.cfc?method=viewSamples&sampleId=113799";
pub(super) const USGS_QUAKES_DOCS: &str = "https://earthquake.usgs.gov/fdsnws/event/1/";
const USGS_QUAKES_API: &str = "https://earthquake.usgs.gov/fdsnws/event/1/query";
pub(crate) const MAP_SCHEMA: &str = "palikoi-macrostrat-map/1";
pub(crate) const FOSSIL_SCHEMA: &str = "palikoi-pbdb-collections/1";
pub(crate) const FAULT_SCHEMA: &str = "palikoi-usgs-qfaults/1";
pub(crate) const EARTHQUAKE_SCHEMA: &str = "palikoi-usgs-earthquakes/1";
pub(crate) const ROCK_SCHEMA: &str = "palikoi-bgs-rock-collections/1";
pub(crate) const ENGINEERING_SCHEMA: &str = "palikoi-bgs-engineering-bedrock/1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Discipline {
    Map,
    Columns,
    MapSources,
    Fossils,
    Boreholes,
    Faults,
    Earthquakes,
    RockSpecimens,
    Engineering,
}

pub(crate) struct Coverage {
    pub(crate) name: &'static str,
    pub(crate) region: &'static str,
    pub(crate) prompt: &'static str,
    pub(crate) count: usize,
}

impl Discipline {
    pub(super) fn coverage(self) -> Coverage {
        let (name, region, prompt, count) = match self {
            Self::Map => (
                "Grand Canyon · large-scale polygons",
                "36.061,-112.116@large",
                "Enter latitude, east longitude and optionally @large, @medium, @small or @tiny.",
                250,
            ),
            Self::Columns => (
                "Grand Canyon · stratigraphic columns",
                "36.061,-112.116",
                "Enter latitude and east longitude in decimal degrees, separated by a comma.",
                250,
            ),
            Self::MapSources => (
                "Grand Canyon · survey source 34",
                "34",
                "Enter the numeric source ID from a Macrostrat map polygon.",
                250,
            ),
            Self::Fossils => (
                "Dorset · Jurassic",
                "-3.1,50.55,-1.7,50.9@Jurassic",
                "Enter west, south, east, north in decimal degrees. Append @Interval to filter by a PBDB time interval.",
                10,
            ),
            Self::Boreholes => (
                "London · Westminster",
                "-0.13,51.50,-0.10,51.52",
                "Enter west, south, east, north in decimal degrees.",
                10,
            ),
            Self::Faults => (
                "San Andreas · Santa Cruz Mountains",
                "-122.1,36.7,-121.4,37.1",
                "Enter west, south, east, north in decimal degrees.",
                10,
            ),
            Self::Earthquakes => (
                "Türkiye · Anatolia & Aegean seismicity",
                "26.0,35.5,45.0,42.5",
                "Enter west, south, east, north in decimal degrees.",
                100,
            ),
            Self::RockSpecimens => (
                "Kinnairdy · BRITROCKS specimen S93839",
                "113799",
                "Enter a numeric BRITROCKS sample ID or west, south, east, north in decimal degrees.",
                10,
            ),
            Self::Engineering => (
                "London · regional engineering geology",
                "-0.13,51.50,-0.10,51.52",
                "Enter west, south, east, north in decimal degrees.",
                10,
            ),
        };
        Coverage {
            name,
            region,
            prompt,
            count,
        }
    }

    pub(super) fn kind(self) -> Option<Kind> {
        match self {
            Self::Map | Self::Engineering => Some(Kind::Areas),
            Self::Fossils | Self::Boreholes | Self::Earthquakes | Self::RockSpecimens => {
                Some(Kind::Points)
            }
            Self::Faults => Some(Kind::Lines),
            Self::Columns | Self::MapSources => None,
        }
    }

    pub(super) fn bounded_page(self) -> bool {
        matches!(
            self,
            Self::Fossils
                | Self::Boreholes
                | Self::Faults
                | Self::Earthquakes
                | Self::RockSpecimens
                | Self::Engineering
        )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn query_coordinate(self, region: &str) -> Option<(f64, f64)> {
        let region = if region == "all" {
            self.coverage().region
        } else {
            region
        };
        if matches!(self, Self::Engineering | Self::Earthquakes) {
            let [west, south, east, north] = bbox(region).ok()?;
            return Some(((south + north) * 0.5, (west + east) * 0.5));
        }
        if self != Self::Map {
            return None;
        }
        let position = region
            .split_once('@')
            .map_or(region, |(position, _)| position);
        let [lat, lon] = numbers(position).ok()?;
        Some((lat, lon))
    }

    pub(super) fn query(self, region: &str, count: usize, offset: usize) -> Result<String, String> {
        let default = self.coverage();
        let region = if region == "all" {
            default.region
        } else {
            region
        };
        if offset != 0 && !self.bounded_page() {
            return Err("This record level does not offer pagination.".into());
        }
        let offset_param = if offset == 0 {
            String::new()
        } else {
            format!("&offset={offset}")
        };
        match self {
            Self::Map | Self::Columns => {
                let (position, scale) = region.split_once('@').unwrap_or((region, ""));
                let [lat, lon] = numbers(position)?;
                if !valid_coordinate(lat, lon) {
                    return Err("Enter a valid latitude and east longitude.".into());
                }
                if self == Self::Columns && scale.is_empty() {
                    return Ok(format!(
                        "{MACROSTRAT_API}/columns?lat={lat}&lng={lon}&response=long"
                    ));
                }
                let scale = if scale.is_empty() { "large" } else { scale };
                if self != Self::Map || !matches!(scale, "tiny" | "small" | "medium" | "large") {
                    return Err("Choose a supported map scale category.".into());
                }
                Ok(format!(
                    "{MACROSTRAT_API}/geologic_units/map?lat={lat}&lng={lon}&format=geojson&scale={scale}"
                ))
            }
            Self::MapSources => {
                let id = region
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|id| *id > 0)
                    .ok_or("Enter a positive Macrostrat source ID.")?;
                Ok(format!("{MACROSTRAT_API}/defs/sources?source_id={id}"))
            }
            Self::Fossils => {
                let (bounds, interval) = region.split_once('@').unwrap_or((region, ""));
                let [west, south, east, north] = bbox(bounds)?;
                let interval = interval.trim();
                if interval.len() > 100 {
                    return Err("The PBDB interval name is too long.".into());
                }
                let filter = if interval.is_empty() {
                    String::new()
                } else {
                    format!("&interval={}", encoded(interval))
                };
                Ok(format!(
                    "{PBDB_API}/occs/list.json?latmin={south}&latmax={north}&lngmin={west}&lngmax={east}{filter}&show=coords%2Cstrat%2Cloc%2Cref&limit={count}&datainfo=&rowcount={offset_param}"
                ))
            }
            Self::Boreholes => {
                bbox(region)?;
                let bbox = region
                    .split(',')
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join("%2C");
                Ok(format!(
                    "{BGS_API}?bbox={bbox}&limit={count}&f=json{offset_param}"
                ))
            }
            Self::Earthquakes => {
                let [west, south, east, north] = bbox(region)?;
                let fdsn_offset = if offset == 0 {
                    String::new()
                } else {
                    format!("&offset={}", offset + 1)
                };
                Ok(format!(
                    "{USGS_QUAKES_API}?format=geojson&minlatitude={south}&maxlatitude={north}&minlongitude={west}&maxlongitude={east}&minmagnitude=3.0&limit={count}&orderby=time{fdsn_offset}"
                ))
            }
            Self::Faults | Self::RockSpecimens | Self::Engineering => {
                if self == Self::RockSpecimens
                    && let Ok(id) = region.trim().parse::<u32>()
                    && id > 0
                {
                    if offset != 0 {
                        return Err("A single BRITROCKS sample ID has no next page.".into());
                    }
                    return Ok(format!(
                        "{BGS_ROCKS}/query?f=geojson&where=SAMPLE_ID%3D{id}&outSR=4326&outFields=%2A&returnGeometry=true"
                    ));
                }
                let [west, south, east, north] = bbox(region)?;
                let (source, filter) = match self {
                    Self::Faults => (USGS_FAULTS, "1%3D1"),
                    Self::RockSpecimens => (BGS_ROCKS, "IMAGE_YN%3D%27Y%27"),
                    _ => (BGS_ENGINEERING, "1%3D1"),
                };
                Ok(format!(
                    "{source}/query?f=geojson&where={filter}&geometry={west}%2C{south}%2C{east}%2C{north}&geometryType=esriGeometryEnvelope&inSR=4326&outSR=4326&spatialRel=esriSpatialRelIntersects&outFields=%2A&orderByFields=OBJECTID&resultOffset={offset}&resultRecordCount={count}&returnGeometry=true"
                ))
            }
        }
    }

    pub(super) fn rows(self, payload: &Value) -> Option<&[Value]> {
        let macro_data = || payload.get("success")?.get("data");
        array(match self {
            Self::Map => macro_data()?.get("features"),
            Self::Columns | Self::MapSources => macro_data(),
            Self::Fossils => payload.get("records"),
            Self::Boreholes
            | Self::Faults
            | Self::Earthquakes
            | Self::RockSpecimens
            | Self::Engineering => payload.get("features"),
        })
    }

    pub(super) fn matched(self, payload: &Value) -> Option<&Value> {
        match self {
            Self::Fossils => payload.get("records_found"),
            Self::Boreholes => payload.get("numberMatched"),
            Self::Earthquakes => payload.get("metadata").and_then(|meta| meta.get("count")),
            _ => None,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Map | Self::Columns | Self::MapSources => {
                "Macrostrat v2 · original survey or study cited with each record"
            }
            Self::Fossils => "Paleobiology Database v1.2 · original references per occurrence",
            Self::Boreholes => "British Geological Survey · Single Onshore Borehole Index",
            Self::Faults => "U.S. Geological Survey · Quaternary Fault and Fold Database",
            Self::Earthquakes => "U.S. Geological Survey · FDSN Event Web Service",
            Self::RockSpecimens => "British Geological Survey GeoIndex · BRITROCKS",
            Self::Engineering => {
                "British Geological Survey GeoIndex · 1:1M Bedrock Engineering Geology"
            }
        }
    }

    fn license(self, payload: &Value) -> Result<String, String> {
        match self {
            Self::Map | Self::Columns | Self::MapSources => {
                let source = payload.get("success").ok_or("Expected a Macrostrat response.")?;
                if source.get("v").and_then(Value::number) != Some(2.0) {
                    return Err("Expected Macrostrat API version 2.".into());
                }
                Ok(required_text(source, "license")?.into())
            }
            Self::Fossils => {
                if payload.get("data_provider").and_then(Value::text) != Some("The Paleobiology Database") {
                    return Err("Expected a PBDB occurrence response with datainfo and rowcount.".into());
                }
                Ok(format!("{} · {}", required_text(payload, "data_license")?, required_text(payload, "license_url")?))
            }
            Self::Boreholes => Ok(BGS_LICENSE.into()),
            Self::Faults => Ok("USGS public data · retain trace-specific credits and cited surveys".into()),
            Self::Earthquakes => Ok("USGS public domain earthquake catalog · retain event IDs and contributing networks".into()),
            Self::RockSpecimens => Ok("Contains British Geological Survey materials © UKRI 2026 · consult GeoIndex terms; linked thin-section images have Open Government Licence terms".into()),
            Self::Engineering => Ok("Contains British Geological Survey materials © UKRI 2026 · consult GeoIndex terms".into()),
        }
    }

    pub(super) fn prepare(self, payload: &Value, rows: &[Value]) -> Result<EarthResponse, String> {
        let license = self.license(payload)?;
        let mut ids = HashSet::with_capacity(rows.len());
        let mut features = Vec::new();
        match self {
            Self::Map => {
                feature_collection(payload.get("success").and_then(|s| s.get("data")))?;
                for row in rows {
                    features.push(map_feature(row, payload)?);
                }
            }
            Self::Columns | Self::MapSources => {
                let key = if self == Self::Columns {
                    "col_id"
                } else {
                    "source_id"
                };
                for row in rows {
                    if !ids.insert(numeric_id(row, key)?) {
                        return Err("Duplicate Macrostrat record ID.".into());
                    }
                }
            }
            Self::Fossils => features = fossils(rows)?,
            Self::Boreholes => {
                feature_collection(Some(payload))?;
                for row in rows {
                    features.push(borehole(row)?);
                }
            }
            Self::Earthquakes => {
                feature_collection(Some(payload))?;
                for (index, row) in rows.iter().enumerate() {
                    features.push(earthquake(row, index, &mut ids)?);
                }
            }
            Self::Faults | Self::RockSpecimens | Self::Engineering => {
                feature_collection(Some(payload))?;
                for row in rows {
                    features.push(match self {
                        Self::Faults => fault(row)?,
                        Self::RockSpecimens => rock(row)?,
                        _ => engineering(row)?,
                    });
                }
            }
        }
        ids.clear();
        if features.iter().any(|feature| !ids.insert(feature.id)) {
            return Err("Duplicate source feature ID.".into());
        }
        Ok(EarthResponse { features, license })
    }

    fn publisher_url(self, payload: &Value) -> Option<String> {
        match self {
            Self::Fossils => payload.get("data_url")?.text().map(str::to_owned),
            Self::Boreholes => array(payload.get("links"))?
                .iter()
                .find(|link| link.get("rel").and_then(Value::text) == Some("self"))?
                .get("href")?
                .text()
                .map(str::to_owned),
            _ => None,
        }
    }

    pub(super) fn to_pack(
        self,
        response: &Response,
        destination: &Path,
        id: &str,
        selected: Option<usize>,
        query_url: Option<&str>,
    ) -> Result<Pack, String> {
        let kind = self
            .kind()
            .ok_or("This record level is metadata. Save the original response as JSON.")?;
        let data = response
            .earth
            .as_ref()
            .ok_or("Use a validated Earth publisher response.")?;
        let records = match selected {
            Some(index) => data
                .features
                .get(index)
                .map(std::slice::from_ref)
                .ok_or("Select a returned atlas record.")?,
            None => data.features.as_slice(),
        };
        if records.is_empty() {
            return Err("There are no atlas records to save in this response.".into());
        }
        let mut file = VectorFile::new();
        for record in records {
            file.feature(record.id, record.color, &record.attributes, &record.parts);
        }
        let returned = response.records().len();
        let coverage = match self {
            Self::Fossils => {
                let occurrences = records
                    .iter()
                    .map(|record| {
                        record
                            .original()
                            .get("occurrences_returned")
                            .and_then(Value::number)
                            .unwrap_or(0.0) as usize
                    })
                    .sum::<usize>();
                format!(
                    "{} collections, {occurrences} of {returned} occurrences in the response",
                    records.len()
                )
            }
            _ => format!(
                "{} of {returned} source features in the response",
                records.len()
            ),
        };
        let (scale, schema) = match self {
            Self::Map => {
                let scale = records[0]
                    .original()
                    .get("source_map_scale")
                    .and_then(Value::text)
                    .filter(|scale| {
                        records.iter().all(|r| {
                            r.original().get("source_map_scale").and_then(Value::text)
                                == Some(*scale)
                        })
                    });
                (
                    scale.unwrap_or("Original survey scale where documented per feature"),
                    MAP_SCHEMA,
                )
            }
            Self::Fossils => (
                "Collection locations · see original coordinate precision fields",
                FOSSIL_SCHEMA,
            ),
            Self::Boreholes => (
                "Index locations · precision per borehole",
                subsurface::INDEX_SCHEMA,
            ),
            Self::Faults => ("Original mapped scale per trace", FAULT_SCHEMA),
            Self::Earthquakes => ("FDSN GeoJSON event catalog (M >= 3.0)", EARTHQUAKE_SCHEMA),
            Self::RockSpecimens => (
                "Specimen locations · original geographic precision per row",
                ROCK_SCHEMA,
            ),
            Self::Engineering => ("1:1,000,000", ENGINEERING_SCHEMA),
            _ => unreachable!("atlas product"),
        };
        let query = query_url
            .map(str::to_owned)
            .or_else(|| self.publisher_url(&response.payload));
        let metadata = Value::object([
            ("file", super::RESPONSE_FILE.into()),
            ("sha256", response.digest.as_str().into()),
            ("query_url", query.map_or(Value::Null, Value::Text)),
        ]);
        let product = response.product;
        let layer = Value::object([
            ("id", product.id.into()),
            ("title", product.name.into()),
            ("file", "records.mlv".into()),
            ("kind", kind.name().into()),
            ("source", self.source().into()),
            ("source_url", product.citation_url.into()),
            ("source_product", product.id.into()),
            ("source_crs", match self {
                Self::Boreholes => "BGS OGC CRS84 response · source British National Grid fields retained",
                Self::Map => "GeoJSON longitude/latitude · original survey CRS retained where verified",
                Self::Faults => "ArcGIS GeoJSON · longitude/latitude in WGS84",
                Self::Earthquakes => "USGS FDSN GeoJSON · WGS84 longitude/latitude with reported depth (km)",
                Self::RockSpecimens => "ArcGIS GeoJSON · WGS84; original British National Grid fields retained",
                Self::Engineering => "ArcGIS GeoJSON reprojected to WGS84 · web service reports EPSG:3857",
                _ => "PBDB present-day longitude/latitude · original fields and precision codes retained",
            }.into()),
            ("license", data.license.as_str().into()),
            ("coverage", coverage.into()),
            ("scale", scale.into()),
            ("description", product.description.into()),
            ("record_schema", schema.into()),
            ("publisher_response", metadata),
            ("default_enabled", Value::Bool(true)),
        ]);
        file.save_with_response(destination, id, product.name, layer, Some(response.raw()))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn metadata_label(self, row: &Value) -> String {
        let (key, field) = if self == Self::Columns {
            ("col_id", "col_name")
        } else {
            ("source_id", "name")
        };
        let id = row
            .get(key)
            .filter(|value| matches!(value, Value::Number(_) | Value::ExactInteger(_)))
            .map_or_else(|| "0".to_owned(), Value::encode);
        let label = row
            .get(field)
            .and_then(Value::text)
            .unwrap_or("Publisher record");
        format!("{label} · {id}")
    }

    pub(super) fn matches_region(self, region: &str, rows: &[Value]) -> Result<(), String> {
        let region = if region == "all" {
            self.coverage().region
        } else {
            region
        };
        if self == Self::RockSpecimens
            && let Ok(requested) = region.trim().parse::<u32>()
        {
            if rows.iter().any(|row| {
                row.get("properties")
                    .and_then(|p| p.get("SAMPLE_ID"))
                    .and_then(Value::number)
                    != Some(f64::from(requested))
            }) {
                return Err("The publisher returned a different BRITROCKS sample ID.".into());
            }
        } else if matches!(
            self,
            Self::Fossils | Self::Boreholes | Self::Earthquakes | Self::RockSpecimens
        ) {
            let bounds = region.split_once('@').map_or(region, |(bounds, _)| bounds);
            let [west, south, east, north] = bbox(bounds)?;
            let tol = if self == Self::Earthquakes { 1e-4 } else { 0.0 };
            let extent = Extent {
                west: west - tol,
                south: south - tol,
                east: east + tol,
                north: north + tol,
            };
            for row in rows {
                let (lon, lat) = if self == Self::Fossils {
                    fossil_point(row)?
                } else if self == Self::Earthquakes {
                    let (lon, lat, _) = earthquake_point(row)?;
                    (lon, lat)
                } else {
                    point(row)?
                };
                if lon < extent.west
                    || lon > extent.east
                    || lat < extent.south
                    || lat > extent.north
                {
                    return Err(
                        "The publisher returned records outside the selected bounds.".into(),
                    );
                }
            }
        }
        Ok(())
    }
}

pub(super) struct EarthResponse {
    pub(super) features: Vec<SourceFeature>,
    pub(super) license: String,
}

impl EarthResponse {
    pub(super) fn more_pages(payload: &Value) -> bool {
        let flag =
            |value: &Value| matches!(value.get("exceededTransferLimit"), Some(Value::Bool(true)));
        flag(payload) || payload.get("properties").is_some_and(flag)
    }
}

type Parts = Vec<(u32, Vec<(f64, f64)>)>;

pub(super) struct SourceFeature {
    id: u32,
    color: [u8; 3],
    pub(super) attributes: Value,
    parts: Parts,
}

impl SourceFeature {
    fn original(&self) -> &Value {
        self.attributes.get("original").expect("source attributes")
    }

    #[cfg(target_os = "macos")]
    pub(super) fn coordinate(&self) -> Option<(f64, f64)> {
        self.parts.first()?.1.first().map(|&(lon, lat)| (lat, lon))
    }
}

fn numbers<const N: usize>(text: &str) -> Result<[f64; N], String> {
    let values = text
        .split(',')
        .map(|part| part.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Enter decimal coordinates separated by commas.")?;
    values
        .try_into()
        .map_err(|_| format!("Enter {N} coordinates separated by commas."))
}

fn bbox(text: &str) -> Result<[f64; 4], String> {
    let [west, south, east, north] = numbers(text)?;
    if !valid_coordinate(south, west)
        || !valid_coordinate(north, east)
        || west >= east
        || south >= north
    {
        return Err(
            "Enter ordered west, south, east, north bounds within the geographic grid.".into(),
        );
    }
    Ok([west, south, east, north])
}

fn encoded(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn feature_collection(value: Option<&Value>) -> Result<(), String> {
    let collection = value
        .filter(|v| v.get("type").and_then(Value::text) == Some("FeatureCollection"))
        .ok_or("Expected a GeoJSON FeatureCollection.")?;
    if let Some(crs) = collection.get("crs")
        && !matches!(
            crs.get("properties")
                .and_then(|p| p.get("name"))
                .and_then(Value::text),
            Some(
                "EPSG:4326"
                    | "urn:ogc:def:crs:EPSG::4326"
                    | "urn:ogc:def:crs:OGC:1.3:CRS84"
                    | "urn:ogc:def:crs:OGC::CRS84"
            )
        )
    {
        return Err("Use GeoJSON in geographic longitude and latitude.".into());
    }
    Ok(())
}

fn numeric_id(row: &Value, field: &str) -> Result<u32, String> {
    row.get(field)
        .and_then(Value::number)
        .filter(|n| n.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(n))
        .map(|n| n as u32)
        .ok_or_else(|| format!("Missing or invalid source ID in {field}."))
}

fn prefixed_id(text: &str, prefix: &str) -> Result<u32, String> {
    text.strip_prefix(prefix)
        .and_then(|part| part.parse::<u32>().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("Invalid source ID {text}."))
}

fn coordinates(value: Option<&Value>) -> Result<(f64, f64), String> {
    let Some([Value::Number(lon), Value::Number(lat)]) = array(value) else {
        return Err("Expected a horizontal position in longitude, latitude order.".into());
    };
    if !valid_coordinate(*lat, *lon) {
        return Err("Coordinate lies outside the geographic grid.".into());
    }
    Ok((*lon, *lat))
}

fn geometry(row: &Value) -> Result<(&str, &Value), String> {
    if row.get("type").and_then(Value::text) != Some("Feature") {
        return Err("Expected a GeoJSON feature.".into());
    }
    let geometry = row.get("geometry").ok_or("Missing GeoJSON geometry.")?;
    Ok((
        required_text(geometry, "type")?,
        geometry.get("coordinates").ok_or("Missing coordinates.")?,
    ))
}

fn point(row: &Value) -> Result<(f64, f64), String> {
    let (kind, coords) = geometry(row)?;
    if kind != "Point" {
        return Err("Expected a GeoJSON Point.".into());
    }
    coordinates(Some(coords))
}

fn polygon(row: &Value) -> Result<Parts, String> {
    let (kind, value) = geometry(row)?;
    let polygons = match kind {
        "Polygon" => Some(std::slice::from_ref(value)),
        "MultiPolygon" => array(Some(value)),
        _ => None,
    }
    .filter(|p| !p.is_empty())
    .ok_or("Expected Polygon or MultiPolygon geometry.")?;
    let mut parts = Vec::new();
    for (group, polygon) in polygons.iter().enumerate() {
        let rings = array(Some(polygon))
            .filter(|rings| !rings.is_empty())
            .ok_or("Missing polygon rings.")?;
        for ring in rings {
            let nodes = array(Some(ring))
                .ok_or("Invalid polygon ring.")?
                .iter()
                .map(|node| coordinates(Some(node)))
                .collect::<Result<Vec<_>, _>>()?;
            if nodes.len() < 4 || nodes.first() != nodes.last() {
                return Err("Expected a closed polygon ring.".into());
            }
            parts.push((group as u32, nodes));
        }
    }
    Ok(parts)
}

fn line(row: &Value) -> Result<Parts, String> {
    let (kind, value) = geometry(row)?;
    let lines = match kind {
        "LineString" => Some(std::slice::from_ref(value)),
        "MultiLineString" => array(Some(value)),
        _ => None,
    }
    .filter(|lines| !lines.is_empty())
    .ok_or("Expected LineString or MultiLineString geometry.")?;
    lines
        .iter()
        .enumerate()
        .map(|(group, line)| {
            let nodes = array(Some(line))
                .filter(|nodes| nodes.len() >= 2)
                .ok_or("A line needs at least two points.")?
                .iter()
                .map(|node| coordinates(Some(node)))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((group as u32, nodes))
        })
        .collect()
}

fn age_range(row: &Value, older: &str, younger: &str) -> Option<(f64, f64)> {
    let old = row.get(older)?.number()?;
    let young = row.get(younger)?.number()?;
    (young.is_finite() && young >= 0.0 && old.is_finite() && old >= young).then_some((old, young))
}

fn age_value(range: Option<(f64, f64)>) -> Value {
    range.map_or(Value::Null, |(older, younger)| {
        Value::object([("older_ma", older.into()), ("younger_ma", younger.into())])
    })
}

fn attrs(label: &str, code: &str, original: Value) -> Value {
    Value::object([
        ("label", label.into()),
        ("code", code.into()),
        ("original", original),
    ])
}

fn map_feature(row: &Value, payload: &Value) -> Result<SourceFeature, String> {
    let properties = row
        .get("properties")
        .ok_or("Missing original map attributes.")?;
    let id = numeric_id(properties, "map_id")?;
    let source = numeric_id(properties, "source_id")?;
    let citation = payload
        .get("success")
        .and_then(|s| s.get("refs"))
        .and_then(|s| s.get(&source.to_string()))
        .and_then(Value::text)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("The polygon is missing its original survey citation.")?;
    let verified_survey = source == 34 && citation.contains("I-2688");
    let name = properties
        .get("name")
        .and_then(Value::text)
        .filter(|name| !name.is_empty())
        .or_else(|| properties.get("strat_name").and_then(Value::text))
        .unwrap_or("Unnamed map unit");
    let color = properties
        .get("color")
        .and_then(Value::text)
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .map_or([235, 160, 105], |rgb| {
            [
                ((rgb >> 16) & 255) as u8,
                ((rgb >> 8) & 255) as u8,
                (rgb & 255) as u8,
            ]
        });
    let original = Value::object([
        ("citation", citation.into()),
        (
            "citation_url",
            if verified_survey {
                GRAND_CANYON_SURVEY.into()
            } else {
                Value::Null
            },
        ),
        (
            "survey_metadata_url",
            format!("{MACROSTRAT_API}/defs/sources?source_id={source}").into(),
        ),
        (
            "source_map_scale",
            if verified_survey {
                "1:100,000".into()
            } else {
                Value::Null
            },
        ),
        (
            "source_map_crs",
            if verified_survey {
                "UTM zone 12 · NAD27".into()
            } else {
                Value::Null
            },
        ),
        (
            "age_range",
            age_value(age_range(properties, "b_age", "t_age")),
        ),
        ("source_properties", properties.clone()),
    ]);
    Ok(SourceFeature {
        id,
        color,
        attributes: attrs(name, &id.to_string(), original),
        parts: polygon(row)?,
    })
}

fn fossil_point(row: &Value) -> Result<(f64, f64), String> {
    let lon = required_text(row, "lng")?
        .parse()
        .map_err(|_| "Invalid PBDB longitude.")?;
    let lat = required_text(row, "lat")?
        .parse()
        .map_err(|_| "Invalid PBDB latitude.")?;
    if !valid_coordinate(lat, lon) {
        return Err("PBDB collection is outside the geographic grid.".into());
    }
    Ok((lon, lat))
}

fn fossils(rows: &[Value]) -> Result<Vec<SourceFeature>, String> {
    let mut occurrences = HashSet::new();
    let mut collections = Vec::<Vec<&Value>>::new();
    let mut by_id = HashMap::new();
    for row in rows {
        let id = prefixed_id(required_text(row, "oid")?, "occ:")?;
        if !occurrences.insert(id) {
            return Err(format!("Duplicate PBDB occurrence {id}."));
        }
        let collection = prefixed_id(required_text(row, "cid")?, "col:")?;
        let index = *by_id.entry(collection).or_insert_with(|| {
            collections.push(Vec::new());
            collections.len() - 1
        });
        collections[index].push(row);
    }
    collections
        .into_iter()
        .map(|rows| {
            let first = rows[0];
            let coord = fossil_point(first)?;
            for row in &rows {
                if fossil_point(row)? != coord {
                    return Err(
                        "PBDB occurrences in one collection disagree on its coordinates.".into(),
                    );
                }
            }
            let cid = required_text(first, "cid")?;
            let id = prefixed_id(cid, "col:")?;
            let label = ["ggc", "sfm", "cny"]
                .into_iter()
                .find_map(|key| {
                    first
                        .get(key)
                        .and_then(Value::text)
                        .filter(|s| !s.trim().is_empty())
                })
                .unwrap_or("Fossil collection");
            let ranges = rows
                .iter()
                .filter_map(|row| age_range(row, "eag", "lag"))
                .collect::<Vec<_>>();
            let range = ranges
                .iter()
                .copied()
                .reduce(|(older, younger), (old, young)| (older.max(old), younger.min(young)));
            let original = Value::object([
                ("collection_id", cid.into()),
                (
                    "citation_url",
                    format!(
                        "https://paleobiodb.org/classic/basicCollectionSearch?collection_no={id}"
                    )
                    .into(),
                ),
                ("horizontal_accuracy_m", Value::Null),
                (
                    "coordinate_precision_code",
                    first.get("prc").cloned().unwrap_or(Value::Null),
                ),
                ("age_range", age_value(range)),
                ("occurrences_with_age_bounds", (ranges.len() as f64).into()),
                ("occurrences_returned", (rows.len() as f64).into()),
                (
                    "source_occurrences",
                    Value::Array(rows.into_iter().cloned().collect()),
                ),
            ]);
            Ok(SourceFeature {
                id,
                color: [231, 169, 251],
                attributes: attrs(label, cid, original),
                parts: vec![(0, vec![coord])],
            })
        })
        .collect()
}

pub(super) fn https_link(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::text)
        .filter(|url| url.starts_with("https://") && !url.chars().any(char::is_whitespace))
}

fn borehole(row: &Value) -> Result<SourceFeature, String> {
    let id = numeric_id(row, "id")?;
    let properties = row
        .get("properties")
        .ok_or("Missing original SOBI attributes.")?;
    if numeric_id(properties, "bgs_id")? != id || properties.get("length").is_none() {
        return Err("Expected a BGS Single Onshore Borehole Index record.".into());
    }
    let reference = required_text(properties, "reference")?;
    let label = properties
        .get("name")
        .and_then(Value::text)
        .filter(|s| !s.is_empty())
        .unwrap_or(reference);
    let precision = properties.get("precision").and_then(Value::text);
    let accuracy = precision.and_then(|s| {
        let mut words = s.strip_prefix('±')?.split_whitespace();
        let n = words.next()?.parse::<f64>().ok()?;
        let unit = words.next()?;
        (words.next().is_none() && n.is_finite() && n > 0.0 && matches!(unit, "METRE" | "METRES"))
            .then_some(n)
    });
    let length = properties
        .get("length")
        .and_then(Value::number)
        .filter(|n| n.is_finite() && *n > 0.0);
    let length_status = match properties.get("length").and_then(Value::number) {
        Some(-1.0) => "confidential",
        Some(0.0) => "unreported or unavailable",
        _ if length.is_some() => "reported",
        _ => "unspecified",
    };
    let original = Value::object([
        ("borehole_id", reference.into()),
        ("reported_length_m", length.map_or(Value::Null, Value::from)),
        ("length_status", length_status.into()),
        ("depth_reference", subsurface::INDEX_DEPTH.into()),
        (
            "horizontal_accuracy_m",
            accuracy.map_or(Value::Null, Value::from),
        ),
        (
            "reported_precision",
            precision.map_or(Value::Null, Value::from),
        ),
        (
            "source_log_url",
            https_link(properties.get("scan_url")).map_or(Value::Null, Value::from),
        ),
        (
            "ags_log_url",
            https_link(properties.get("ags_log_url")).map_or(Value::Null, Value::from),
        ),
        ("source_feature", row.clone()),
    ]);
    let attributes = attrs(label, reference, original);
    Ok(SourceFeature {
        id,
        color: [103, 200, 216],
        attributes,
        parts: vec![(0, vec![point(row)?])],
    })
}

fn fault(row: &Value) -> Result<SourceFeature, String> {
    let id = numeric_id(row, "id")?;
    let properties = row
        .get("properties")
        .ok_or("Missing original USGS fault attributes.")?;
    if numeric_id(properties, "OBJECTID")? != id || properties.get("mapped_certainty").is_none() {
        return Err("Expected a USGS Quaternary Fault and Fold Database trace.".into());
    }
    let name = required_text(properties, "fault_name")?;
    let field = |key| properties.get(key).cloned().unwrap_or(Value::Null);
    let url = https_link(properties.get("archive_pdf"))
        .or_else(|| https_link(properties.get("fault_url")));
    let original = Value::object([
        ("fault_id", field("fault_id")),
        ("section_id", field("section_id")),
        ("section_name", field("section_name")),
        ("mapping_method", field("linetype")),
        ("mapped_certainty", field("mapped_certainty")),
        ("activity_age_class", field("age")),
        ("source_map_scale", field("mapped_scale")),
        ("citation_url", url.map_or(Value::Null, Value::from)),
        ("source_properties", properties.clone()),
    ]);
    Ok(SourceFeature {
        id,
        color: [249, 169, 112],
        attributes: attrs(name, &id.to_string(), original),
        parts: line(row)?,
    })
}

fn rock(row: &Value) -> Result<SourceFeature, String> {
    let id = numeric_id(row, "id")?;
    let properties = row
        .get("properties")
        .ok_or("Missing original BGS rock attributes.")?;
    if numeric_id(properties, "OBJECTID")? != id {
        return Err("Expected a BGS GeoIndex rock sample point.".into());
    }
    let sample = numeric_id(properties, "SAMPLE_ID")?;
    let registration = required_text(properties, "SAMPLE_NUMBER")?;
    let name = properties
        .get("ROCK_NAME")
        .and_then(Value::text)
        .unwrap_or("Rock specimen");
    let kinnairdy = sample == 113799 && registration == "S93839";
    let original = Value::object([
        ("britrocks_sample_id", f64::from(sample).into()),
        ("registration", registration.into()),
        (
            "reported_precision",
            properties.get("PRECISION").cloned().unwrap_or(Value::Null),
        ),
        (
            "citation_url",
            if kinnairdy {
                KINNAIRDY_SECTION.into()
            } else {
                format!("{BRITROCKS}&sampleId={sample}").into()
            },
        ),
        (
            "field_of_view_mm_approx",
            if kinnairdy { 31.0.into() } else { Value::Null },
        ),
        ("source_feature", row.clone()),
    ]);
    Ok(SourceFeature {
        id,
        color: [231, 202, 126],
        attributes: attrs(name, registration, original),
        parts: vec![(0, vec![point(row)?])],
    })
}

fn engineering(row: &Value) -> Result<SourceFeature, String> {
    let id = numeric_id(row, "id")?;
    let properties = row
        .get("properties")
        .ok_or("Missing original BGS engineering attributes.")?;
    if numeric_id(properties, "OBJECTID")? != id {
        return Err("Expected a BGS engineering geology unit.".into());
    }
    let description = required_text(properties, "ENG_DESC")?;
    let original = Value::object([
        ("engineering_class", description.into()),
        ("source_map_scale", "1:1,000,000".into()),
        ("citation_url", BGS_ENGINEERING.into()),
        ("source_properties", properties.clone()),
    ]);
    Ok(SourceFeature {
        id,
        color: [134, 170, 183],
        attributes: attrs(description, &id.to_string(), original),
        parts: polygon(row)?,
    })
}

fn earthquake_point(row: &Value) -> Result<(f64, f64, Option<f64>), String> {
    let (kind, coords) = geometry(row)?;
    if kind != "Point" {
        return Err("Expected a GeoJSON Point for earthquake hypocenter.".into());
    }
    let numbers = array(Some(coords)).ok_or("Expected earthquake coordinates.")?;
    if numbers.len() < 2 {
        return Err("Expected longitude and latitude for earthquake hypocenter.".into());
    }
    let lon = numbers[0].number().ok_or("Invalid earthquake longitude.")?;
    let lat = numbers[1].number().ok_or("Invalid earthquake latitude.")?;
    if !valid_coordinate(lat, lon) {
        return Err("Earthquake coordinate lies outside the geographic grid.".into());
    }
    let depth_km = numbers
        .get(2)
        .and_then(Value::number)
        .filter(|d| d.is_finite());
    Ok((lon, lat, depth_km))
}

fn earthquake(row: &Value, index: usize, seen: &mut HashSet<u32>) -> Result<SourceFeature, String> {
    let (lon, lat, depth_km) = earthquake_point(row)?;
    let properties = row
        .get("properties")
        .ok_or("Missing USGS earthquake event properties.")?;
    let event_id = row
        .get("id")
        .and_then(Value::text)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("eq-{}", index + 1));
    let mut hash: u32 = 2_166_136_261;
    for byte in event_id.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    let mut id = hash.max(1);
    while seen.contains(&id) {
        id = id.wrapping_add(1).max(1);
    }
    seen.insert(id);
    let mag = properties.get("mag").and_then(Value::number);
    let place = properties
        .get("place")
        .and_then(Value::text)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unreported locality");
    let label = match mag {
        Some(m) => format!("M{m:.1} · {place}"),
        None => place.to_owned(),
    };
    let code = match depth_km {
        Some(d) => format!("{event_id} · {d:.1} km"),
        None => event_id.clone(),
    };
    let color = match mag.unwrap_or(3.0) {
        m if m >= 6.0 => [244, 102, 92],
        m if m >= 5.0 => [247, 159, 122],
        m if m >= 4.0 => [244, 200, 118],
        _ => [138, 200, 214],
    };
    let mut original = Vec::from([
        ("event_id", event_id.into()),
        ("place", place.into()),
        ("magnitude", mag.map_or(Value::Null, Value::from)),
        (
            "magnitude_type",
            properties.get("magType").cloned().unwrap_or(Value::Null),
        ),
        ("depth_km", depth_km.map_or(Value::Null, Value::from)),
        (
            "time_utc_ms",
            properties.get("time").cloned().unwrap_or(Value::Null),
        ),
        ("horizontal_accuracy_m", Value::Null),
        (
            "citation_url",
            https_link(properties.get("url"))
                .unwrap_or(USGS_QUAKES_DOCS)
                .into(),
        ),
        ("source_properties", properties.clone()),
    ]);
    if let Some(alert) = properties
        .get("alert")
        .filter(|v| !matches!(v, Value::Null))
    {
        original.push(("alert", alert.clone()));
    }
    Ok(SourceFeature {
        id,
        color,
        attributes: attrs(&label, &code, Value::object(original)),
        parts: vec![(0, vec![(lon, lat)])],
    })
}
