//! Coordinate-distance profiles sampled from one selected native elevation grid.

use super::{Dataset, Grid, GridCell, Kind, Layer, Pack, valid_coordinate};
use crate::data::Body;
use crate::experiment::Coordinate;
use crate::export::csv_text;
use crate::geometry::Vec3;
use std::fmt::Write as _;

const CSV_FORMAT: &str = "mantlume-terrain-profile-csv/1";
pub(super) const SPHERICAL_RADIUS_SOURCE: &str = "https://nssdc.gsfc.nasa.gov/planetary/factsheet/";
pub(super) const EARTH_RADIUS_M: f64 = 6_371_000.0;

pub(crate) fn radius(body: Body) -> Option<f64> {
    match body {
        Body::Earth => Some(EARTH_RADIUS_M),
        Body::Moon => Some(1_737_400.0),
        Body::Mars => Some(3_389_500.0),
        _ => None,
    }
}

pub(crate) fn elevation_grid<'a>(
    pack: &Pack,
    layer: &'a Layer,
) -> Result<Option<&'a Grid>, String> {
    if layer.kind != Kind::Grid {
        return Ok(None);
    }
    let Dataset::Grid(grid) = layer.dataset()? else {
        return Ok(None);
    };
    let known = matches!(
        (
            pack.body,
            pack.id.as_str(),
            pack.version.as_str(),
            layer.id.as_str()
        ),
        (
            Body::Earth,
            "earth-relief-etopo2",
            "1.0.0",
            "etopo2-elevation"
        ) | (Body::Moon, "moon-relief-lola16", "1.0.0", "lola-elevation")
            | (Body::Mars, "mars-relief-mola16", "1.0.0", "mola-elevation")
    );
    Ok(
        (grid.units == "m" && (known || grid.quantity.as_deref() == Some("surface-elevation")))
            .then_some(grid),
    )
}

pub(crate) struct Sample {
    pub(crate) coordinate: Coordinate,
    pub(crate) distance_m: f64,
    pub(crate) cell: Option<GridCell>,
}

impl Sample {
    pub(crate) fn elevation_m(&self) -> Option<f64> {
        self.cell.as_ref()?.value
    }
}

pub(crate) struct Profile {
    body: Body,
    pack: String,
    version: String,
    layer: String,
    pub(crate) title: String,
    pub(crate) datum: String,
    source: String,
    source_url: String,
    source_product: String,
    license: String,
    manifest_sha256: String,
    layer_sha256: String,
    pub(crate) scale: String,
    radius_m: f64,
    pub(crate) samples: Vec<Sample>,
}

impl Profile {
    pub(crate) fn sample(
        pack: &Pack,
        layer: &Layer,
        start: Coordinate,
        finish: Coordinate,
        count: usize,
    ) -> Result<Self, String> {
        let radius_m = radius(pack.body)
            .ok_or("Terrain sections use the Earth, Moon or Mars reference sphere.")?;
        let grid = elevation_grid(pack, layer)?
            .ok_or("Choose a quantitative surface-elevation grid in metres.")?;
        if !valid_coordinate(start.lat, start.lon) || !valid_coordinate(finish.lat, finish.lon) {
            return Err(
                "Use latitude ±90° and east longitude ±180° for the section endpoints.".into(),
            );
        }
        if !(2..=20_000).contains(&count) {
            return Err(
                "Choose between 2 and 20,000 section samples, including the endpoints.".into(),
            );
        }

        let a = Vec3::from_geo(start.lat, start.lon);
        let b = Vec3::from_geo(finish.lat, finish.lon);
        let perpendicular = a.cross(b);
        let sine = perpendicular.norm();
        let cosine = a.dot(b);
        if sine <= 1e-12 {
            return Err("Choose distinct section endpoints that are less than 180° apart.".into());
        }
        let tangent = perpendicular.cross(a) / sine;
        let angle = sine.atan2(cosine);
        let samples = (0..count)
            .map(|index| {
                let along = angle * index as f64 / (count - 1) as f64;
                let coordinate = if index == 0 {
                    start
                } else if index == count - 1 {
                    finish
                } else {
                    let (sine, cosine) = along.sin_cos();
                    let (lat, lon) = (a * cosine + tangent * sine).geo();
                    Coordinate { lat, lon }
                };
                Sample {
                    coordinate,
                    distance_m: radius_m * along,
                    cell: grid.cell(coordinate.lat, coordinate.lon),
                }
            })
            .collect();
        Ok(Self {
            body: pack.body,
            pack: pack.id.clone(),
            version: pack.version.clone(),
            layer: layer.id.clone(),
            title: layer.title.clone(),
            datum: grid.datum.clone(),
            source: layer.source.clone(),
            source_url: layer.source_url.clone(),
            source_product: layer.source_product.clone().unwrap_or_default(),
            license: layer.license.clone(),
            manifest_sha256: pack.manifest_sha256().into(),
            layer_sha256: layer.digest()?.into(),
            scale: layer.scale.clone(),
            radius_m,
            samples,
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn coverage(&self) -> (usize, usize, usize) {
        let observed = self
            .samples
            .iter()
            .filter(|sample| sample.elevation_m().is_some())
            .count();
        let outside = self
            .samples
            .iter()
            .filter(|sample| sample.cell.is_none())
            .count();
        (observed, self.samples.len() - observed - outside, outside)
    }

    pub(crate) fn csv(&self) -> String {
        let mut output = concat!(
            "format,body,pack,pack_version,layer,layer_title,source,source_url,source_product,license,native_scale,",
            "vertical_datum,manifest_sha256,layer_sha256,horizontal_radius_source,horizontal_radius_m,",
            "sample_index,distance_m,latitude_deg,longitude_east_deg,grid_row,grid_column,coverage,elevation_m\r\n",
        ).to_owned();
        let prefix = [
            CSV_FORMAT,
            self.body.name(),
            &self.pack,
            &self.version,
            &self.layer,
            &self.title,
            &self.source,
            &self.source_url,
            &self.source_product,
            &self.license,
            &self.scale,
            &self.datum,
            &self.manifest_sha256,
            &self.layer_sha256,
            SPHERICAL_RADIUS_SOURCE,
        ]
        .map(csv_text)
        .join(",");
        for (index, sample) in self.samples.iter().enumerate() {
            let (row, column, coverage) = match &sample.cell {
                Some(cell) => (
                    cell.row.to_string(),
                    cell.column.to_string(),
                    if cell.value.is_some() {
                        "observed"
                    } else {
                        "no-data"
                    },
                ),
                None => (String::new(), String::new(), "outside-grid"),
            };
            let elevation = sample
                .elevation_m()
                .map_or(String::new(), |m| m.to_string());
            write!(
                output,
                "{prefix},{},{index},{},{},{},{row},{column},{coverage},{elevation}\r\n",
                self.radius_m, sample.distance_m, sample.coordinate.lat, sample.coordinate.lon,
            )
            .expect("write terrain sample to CSV string");
        }
        output
    }
}
