//! Ordnance Survey OSTN15 horizontal grid shifts, using the original 1 km developer grid.

use super::{FORMAT, GRS80, national_grid_inverse};
use crate::{
    experiment::{fields, label},
    json::Value,
    packs::{read_at_most, sha256_hex},
    research::{bounded, receipt},
};
use std::path::Path;

const COLUMNS: usize = 701;
const ROWS: usize = 1251;
const STEP_M: f64 = 1_000.0;
const EAST_MAX: f64 = (COLUMNS - 1) as f64 * STEP_M;
const NORTH_MAX: f64 = (ROWS - 1) as f64 * STEP_M;
const HEADER: &str = "Point_ID,ETRS89_Easting,ETRS89_Northing,ETRS89_OSGB36_EShift,ETRS89_OSGB36_NShift,ETRS89_ODN_HeightShift,Height_Datum_Flag";
const SOURCE: &str =
    "https://www.ordnancesurvey.co.uk/geodesy-positioning/coordinate-transformations/resources";

struct Grid(Vec<[f64; 2]>);

impl Grid {
    fn read(path: &Path, expected: &str) -> Result<Self, String> {
        let bytes = read_at_most(path, 45 * 1024 * 1024)?;
        if sha256_hex(&bytes) != expected {
            return Err("OSTN15 grid bytes differ from the specified SHA-256.".into());
        }
        let mut lines = std::str::from_utf8(&bytes)
            .map_err(|_| "Use the UTF-8 OSTN15 developer grid.")?
            .lines();
        if lines.next() != Some(HEADER) {
            return Err(
                "Use OSTN15_OSGM15_DataFile.txt from the Ordnance Survey developer pack.".into(),
            );
        }
        let mut shifts = Vec::with_capacity(COLUMNS * ROWS);
        for (index, line) in lines.enumerate() {
            let mut fields = line.split(',');
            let id = fields.next().and_then(|x| x.parse::<usize>().ok());
            let east = fields.next().and_then(|x| x.parse::<usize>().ok());
            let north = fields.next().and_then(|x| x.parse::<usize>().ok());
            if index >= COLUMNS * ROWS
                || id != Some(index + 1)
                || east != Some(index % COLUMNS * 1000)
                || north != Some(index / COLUMNS * 1000)
            {
                return Err(format!(
                    "Invalid OSTN15 1 km grid node at line {}.",
                    index + 2
                ));
            }
            let mut shift = || {
                fields
                    .next()
                    .and_then(|x| x.parse::<f64>().ok())
                    .filter(|x| x.abs() <= 250.0)
                    .ok_or("Invalid OSTN15 horizontal shift.")
            };
            shifts.push([shift()?, shift()?]);
        }
        if shifts.len() != COLUMNS * ROWS {
            return Err("The OSTN15 developer grid is incomplete.".into());
        }
        Ok(Self(shifts))
    }

    fn shift(&self, east: f64, north: f64) -> [f64; 2] {
        let east = east.clamp(0.0, EAST_MAX) / STEP_M;
        let north = north.clamp(0.0, NORTH_MAX) / STEP_M;
        let x = (east as usize).min(COLUMNS - 2);
        let y = (north as usize).min(ROWS - 2);
        let dx = east - x as f64;
        let dy = north - y as f64;
        let lower = y * COLUMNS + x;
        let upper = lower + COLUMNS;
        [0, 1].map(|axis| {
            let bottom = (1.0 - dx) * self.0[lower][axis] + dx * self.0[lower + 1][axis];
            let top = (1.0 - dx) * self.0[upper][axis] + dx * self.0[upper + 1][axis];
            (1.0 - dy) * bottom + dy * top
        })
    }

    fn inverse(&self, east: f64, north: f64) -> Result<(f64, f64), String> {
        let (mut x, mut y) = (east, north);
        for _ in 0..12 {
            let [dx, dy] = self.shift(x, y);
            let (next_x, next_y) = (east - dx, north - dy);
            if (next_x - x).abs().max((next_y - y).abs()) <= 0.000_01 {
                if !(0.0..=EAST_MAX).contains(&next_x) || !(0.0..=NORTH_MAX).contains(&next_y) {
                    return Err("Coordinate lies beyond the OSTN15 horizontal grid.".into());
                }
                return national_grid_inverse(next_x, next_y, GRS80)
                    .map(|(lat, lon)| (lat.to_degrees(), lon.to_degrees()));
            }
            (x, y) = (next_x, next_y);
        }
        Err("OSTN15 inversion failed to converge.".into())
    }
}

pub(super) fn convert(request: &Value, pin: &Value) -> Result<Value, String> {
    fields(pin, "OSTN15 grid", &["path", "sha256"])?;
    let sha256 = label(pin, "sha256")?;
    let east = bounded(request, "easting_m", -250.0, EAST_MAX + 250.0)?;
    let north = bounded(request, "northing_m", -250.0, NORTH_MAX + 250.0)?;
    let grid = Grid::read(Path::new(label(pin, "path")?), sha256)?;
    let (latitude, longitude) = grid.inverse(east, north)?;
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("latitude_deg", latitude.into()),
            ("longitude_deg", longitude.into()),
            ("datum", "ETRS89".into()),
            ("algorithm", "ostn15-bilinear-grid-inverse/v1".into()),
            ("approximate_datum_accuracy_m", Value::Null),
            ("grid_sha256", sha256.into()),
            ("grid_publisher", "Ordnance Survey".into()),
            ("grid_source_url", SOURCE.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Vec3;
    use std::fs;

    #[test]
    #[ignore = "requires the independently published Ordnance Survey developer pack"]
    fn published_grid_passes_all_survey_controls() {
        let directory =
            std::env::var_os("PALIKOI_OSTN15_CONTROL").expect("set developer directory");
        let path = Path::new(&directory);
        let grid = Grid::read(
            &path.join("OSTN15_OSGM15_DataFile.txt"),
            "2bb62cf2a1d000f5ce0bbead91eebdf1c72902cc94c7e76ca368e46ff6db5221",
        )
        .unwrap();
        let inputs =
            fs::read_to_string(path.join("OSTN15_OSGM15_TestInput_OSGBtoETRS.txt")).unwrap();
        let outputs =
            fs::read_to_string(path.join("OSTN15_OSGM15_TestOutput_OSGBtoETRS.txt")).unwrap();
        let expected = outputs
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut cols = line.split(',');
                let id = cols.next()?;
                (cols.next()? == "RESULT").then_some(())?;
                Some((id, (cols.next()?, cols.next()?)))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut max_error: f64 = 0.0;
        let mut checked = 0;
        for line in inputs
            .lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
        {
            let cols: Vec<_> = line.split(',').collect();
            let reported = expected[cols[0]];
            let (lat, lon) = grid
                .inverse(cols[1].parse().unwrap(), cols[2].parse().unwrap())
                .unwrap();
            let computed = Vec3::from_geo(lat, lon);
            let independent =
                Vec3::from_geo(reported.0.parse().unwrap(), reported.1.parse().unwrap());
            let error_m = 6_371_000.0
                * computed
                    .cross(independent)
                    .norm()
                    .atan2(computed.dot(independent));
            max_error = max_error.max(error_m);
            checked += 1;
        }
        assert_eq!(checked, expected.len());
        assert!(
            checked >= 40 && max_error < 1.0,
            "{checked} controls, worst {max_error} m"
        );
        eprintln!("OSTN15: {checked} publisher controls, maximum error {max_error:.6} m");
    }
}
