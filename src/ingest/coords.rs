//! Geographic parsing and inverse projections with explicit datum metadata.

#[path = "ostn15.rs"]
mod ostn15;

use crate::{
    experiment::{field, fields, label},
    json::Value,
    packs::age_table,
    research::{bounded, count, receipt},
};

const WGS84: (f64, f64) = (6_378_137.0, 298.257_223_563);
const GRS80: (f64, f64) = (6_378_137.0, 298.257_222_101);
const AIRY_1830: (f64, f64) = (6_377_563.396, 299.324_964_6);
pub(crate) const FORMAT: &str = "palikoi-coordinate-conversion/1";

pub(super) fn angle(raw: &str, latitude: bool, decimal: char) -> Option<f64> {
    let text = raw.trim();
    let hemisphere = text
        .chars()
        .last()
        .map(|letter| letter.to_ascii_uppercase())
        .filter(|letter| matches!(letter, 'N' | 'S' | 'E' | 'W'));
    let text = if let Some(letter) = hemisphere {
        if matches!(letter, 'N' | 'S') != latitude {
            return None;
        }
        text.get(..text.len() - 1)?.trim_end()
    } else {
        text
    };
    let explicit_sign = text.starts_with(['+', '-', '−', '－', '＋']);
    let normalized = text.replace(['°', 'º', '\'', '′', '"', '″', ':'], " ");
    let parts = normalized
        .split_whitespace()
        .map(|part| age_table::number(part, decimal))
        .collect::<Option<Vec<_>>>()?;
    let (degrees, minutes, seconds) = match parts.as_slice() {
        [degrees] => (*degrees, 0.0, 0.0),
        [degrees, minutes] if degrees.fract() == 0.0 => (*degrees, *minutes, 0.0),
        [degrees, minutes, seconds] if degrees.fract() == 0.0 && minutes.fract() == 0.0 => {
            (*degrees, *minutes, *seconds)
        }
        _ => return None,
    };
    if !(0.0..60.0).contains(&minutes) || !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let negative = if let Some(letter) = hemisphere {
        let west_or_south = matches!(letter, 'S' | 'W');
        if explicit_sign && degrees.is_sign_negative() != west_or_south {
            return None;
        }
        west_or_south
    } else {
        degrees.is_sign_negative()
    };
    let magnitude = degrees.abs() + minutes / 60.0 + seconds / 3600.0;
    let maximum = if latitude { 90.0 } else { 180.0 };
    (magnitude <= maximum).then_some(if negative { -magnitude } else { magnitude })
}

fn eccentricity_squared(inverse_flattening: f64) -> f64 {
    let flattening = 1.0 / inverse_flattening;
    flattening * (2.0 - flattening)
}

fn utm(easting: f64, northing: f64, zone: usize, south: bool, ellipsoid: (f64, f64)) -> (f64, f64) {
    // NOAA NOS NGS 5, inverse Transverse Mercator series.
    let scale = 0.9996;
    let (a, inverse_flattening) = ellipsoid;
    let e2 = eccentricity_squared(inverse_flattening);
    let e4 = e2 * e2;
    let e6 = e4 * e2;
    let e_prime2 = e2 / (1.0 - e2);
    let meridian = (northing - if south { 10_000_000.0 } else { 0.0 }) / scale;
    let mu = meridian / (a * (1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0));
    let root = (1.0 - e2).sqrt();
    let n = (1.0 - root) / (1.0 + root);
    let foot = mu
        + (1.5 * n - 27.0 * n.powi(3) / 32.0) * (2.0 * mu).sin()
        + (21.0 * n.powi(2) / 16.0 - 55.0 * n.powi(4) / 32.0) * (4.0 * mu).sin()
        + 151.0 * n.powi(3) / 96.0 * (6.0 * mu).sin()
        + 1097.0 * n.powi(4) / 512.0 * (8.0 * mu).sin();

    let (sine, cosine) = foot.sin_cos();
    let tangent = sine / cosine;
    let t = tangent.powi(2);
    let c = e_prime2 * cosine.powi(2);
    let denom = 1.0 - e2 * sine.powi(2);
    let nu = a / denom.sqrt();
    let rho = a * (1.0 - e2) / denom.powf(1.5);
    let d = (easting - 500_000.0) / (nu * scale);
    let latitude = foot
        - nu * tangent / rho
            * (d.powi(2) / 2.0
                - (5.0 + 3.0 * t + 10.0 * c - 4.0 * c * c - 9.0 * e_prime2) * d.powi(4) / 24.0
                + (61.0 + 90.0 * t + 298.0 * c + 45.0 * t * t - 252.0 * e_prime2 - 3.0 * c * c)
                    * d.powi(6)
                    / 720.0);
    let longitude = (d - (1.0 + 2.0 * t + c) * d.powi(3) / 6.0
        + (5.0 - 2.0 * c + 28.0 * t - 3.0 * c * c + 8.0 * e_prime2 + 24.0 * t * t) * d.powi(5)
            / 120.0)
        / cosine;
    let central = zone as f64 * 6.0 - 183.0;
    (
        latitude.to_degrees(),
        (central + longitude.to_degrees() + 180.0).rem_euclid(360.0) - 180.0,
    )
}

fn national_grid_inverse(
    easting: f64,
    northing: f64,
    ellipsoid: (f64, f64),
) -> Result<(f64, f64), String> {
    // Ordnance Survey, A Guide to Coordinate Systems in Great Britain, Annex C.
    let (a, inverse_flattening) = ellipsoid;
    let b = a * (1.0 - 1.0 / inverse_flattening);
    let e2 = eccentricity_squared(inverse_flattening);
    let scale = 0.999_601_271_7;
    let origin = 49.0_f64.to_radians();
    let n = (a - b) / (a + b);
    let arc = |phi: f64| {
        let delta = phi - origin;
        let sum = phi + origin;
        b * scale
            * ((1.0 + n + 1.25 * n.powi(2) + 1.25 * n.powi(3)) * delta
                - (3.0 * n + 3.0 * n.powi(2) + 21.0 * n.powi(3) / 8.0) * delta.sin() * sum.cos()
                + (15.0 * n.powi(2) / 8.0 + 15.0 * n.powi(3) / 8.0)
                    * (2.0 * delta).sin()
                    * (2.0 * sum).cos()
                - 35.0 * n.powi(3) / 24.0 * (3.0 * delta).sin() * (3.0 * sum).cos())
    };
    let meridian = northing + 100_000.0;
    let mut phi = origin;
    for _ in 0..8 {
        phi += (meridian - arc(phi)) / (a * scale);
    }
    if (meridian - arc(phi)).abs() > 1e-5 {
        return Err("British National Grid inverse failed to converge.".into());
    }

    let (sine, cosine) = phi.sin_cos();
    let t = (sine / cosine).powi(2);
    let denom = 1.0 - e2 * sine.powi(2);
    let nu = a * scale / denom.sqrt();
    let rho = a * scale * (1.0 - e2) / denom.powf(1.5);
    let eta2 = nu / rho - 1.0;
    let d = easting - 400_000.0;
    let lat = phi - phi.tan() * d.powi(2) / (2.0 * rho * nu)
        + phi.tan() * (5.0 + 3.0 * t + eta2 - 9.0 * t * eta2) * d.powi(4)
            / (24.0 * rho * nu.powi(3))
        - phi.tan() * (61.0 + 90.0 * t + 45.0 * t * t) * d.powi(6) / (720.0 * rho * nu.powi(5));
    let lon = (-2.0_f64).to_radians() + d / (cosine * nu)
        - (nu / rho + 2.0 * t) * d.powi(3) / (6.0 * cosine * nu.powi(3))
        + (5.0 + 28.0 * t + 24.0 * t * t) * d.powi(5) / (120.0 * cosine * nu.powi(5))
        - (61.0 + 662.0 * t + 1320.0 * t * t + 720.0 * t.powi(3)) * d.powi(7)
            / (5040.0 * cosine * nu.powi(7));

    Ok((lat, lon))
}

fn british_grid(easting: f64, northing: f64) -> Result<(f64, f64), String> {
    let (lat, lon) = national_grid_inverse(easting, northing, AIRY_1830)?;
    // OSGB36 to WGS84, using the Ordnance Survey position-vector convention.
    let (a, inverse_flattening) = AIRY_1830;
    let e2 = eccentricity_squared(inverse_flattening);
    let (sine, cosine) = lat.sin_cos();
    let nu = a / (1.0 - e2 * sine.powi(2)).sqrt();
    let (x, y, z) = (
        nu * cosine * lon.cos(),
        nu * cosine * lon.sin(),
        nu * (1.0 - e2) * sine,
    );
    let [rx, ry, rz] = [0.1502_f64, 0.2470, 0.8421].map(|sec| (sec / 3600.0).to_radians());
    let scale = 1.0 - 20.4894e-6;
    let (x, y, z) = (
        446.448 + scale * x - rz * y + ry * z,
        -125.157 + rz * x + scale * y - rx * z,
        542.060 - ry * x + rx * y + scale * z,
    );
    let p = x.hypot(y);
    let (a, invf) = WGS84;
    let e2 = eccentricity_squared(invf);
    let mut lat = z.atan2(p * (1.0 - e2));
    for _ in 0..6 {
        let nu = a / (1.0 - e2 * lat.sin().powi(2)).sqrt();
        lat = (z + e2 * nu * lat.sin()).atan2(p);
    }
    Ok((lat.to_degrees(), y.atan2(x).to_degrees()))
}

pub(crate) fn convert(request: &Value) -> Result<Value, String> {
    let system = label(request, "system")?;
    let (lat, lon, datum, transform, limit) = match system {
        "geographic" => {
            fields(
                request,
                "geographic coordinates",
                &["system", "latitude", "longitude", "decimal"],
            )?;
            let decimal = match request.get("decimal").and_then(Value::text).unwrap_or(".") {
                "." => '.',
                "," => ',',
                _ => return Err("Use a decimal point or comma.".into()),
            };
            let axis = |key, latitude| {
                let value = field(request, key)?;
                let text = value.text().map_or_else(|| value.encode(), str::to_owned);
                angle(
                    &text,
                    latitude,
                    if value.text().is_some() { decimal } else { '.' },
                )
                .ok_or_else(|| format!("Invalid {key} as decimal degrees, DDM or DMS."))
            };
            (
                axis("latitude", true)?,
                axis("longitude", false)?,
                "unspecified",
                "angular-notation/v1",
                Value::Null,
            )
        }
        "utm" => {
            fields(
                request,
                "UTM coordinates",
                &[
                    "system",
                    "easting_m",
                    "northing_m",
                    "zone",
                    "hemisphere",
                    "datum",
                ],
            )?;
            let datum = label(request, "datum")?;
            let ellipsoid = match datum {
                "WGS84" => WGS84,
                "NAD83" => GRS80,
                _ => return Err("Choose WGS84 or NAD83 for the UTM datum.".into()),
            };
            let south = match label(request, "hemisphere")? {
                "north" | "N" => false,
                "south" | "S" => true,
                _ => return Err("Choose north or south for the UTM hemisphere.".into()),
            };
            let (lat, lon) = utm(
                bounded(request, "easting_m", 100_000.0, 900_000.0)?,
                bounded(request, "northing_m", 0.0, 10_000_000.0)?,
                count(request, "zone", 1, 60)?,
                south,
                ellipsoid,
            );
            if !(if south { -80.0..=0.0 } else { 0.0..=84.0 }).contains(&lat) {
                return Err("UTM northing is outside the selected hemisphere's coverage.".into());
            }
            (lat, lon, datum, "utm-inverse-ngs/v1", Value::Null)
        }
        "osgb36" => {
            fields(
                request,
                "British National Grid coordinates",
                &["system", "easting_m", "northing_m", "ostn15"],
            )?;
            if let Some(pin) = request.get("ostn15") {
                return ostn15::convert(request, pin);
            }
            let easting = bounded(request, "easting_m", 0.0, 700_000.0)?;
            let northing = bounded(request, "northing_m", 0.0, 1_300_000.0)?;
            let (lat, lon) = british_grid(easting, northing)?;
            (lat, lon, "WGS84", "osgb36-helmert/v1", 3.0.into())
        }
        _ => return Err("Choose geographic, utm, or osgb36.".into()),
    };
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("latitude_deg", lat.into()),
            ("longitude_deg", lon.into()),
            ("datum", datum.into()),
            ("algorithm", transform.into()),
            ("approximate_datum_accuracy_m", limit),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dms_ddm_and_signs() {
        assert!((angle("37°45'18.2\"N", true, '.').unwrap() - 37.7550555556).abs() < 1e-10);
        assert!((angle("37° 45.303' S", true, '.').unwrap() + 37.75505).abs() < 1e-10);
        assert_eq!(angle("-0°30'W", false, '.'), Some(-0.5));
        assert_eq!(angle("+42 W", false, '.'), None);
        assert_eq!(angle("37°60' N", true, '.'), None);
        assert_eq!(angle("90° 1' N", true, '.'), None);
    }

    #[test]
    fn inverse_projections_match_independent_controls() {
        let (lat, lon) = utm(448_251.795, 5_411_932.678, 31, false, WGS84);
        assert!((lat - 48.8582).abs() < 2e-7, "{lat}");
        assert!((lon - 2.2945).abs() < 2e-7, "{lon}");
        let (lat, lon) = utm(500_000.0, 10_000_000.0, 56, true, GRS80);
        assert!(lat.abs() < 1e-12);
        assert!((lon - 153.0).abs() < 1e-12);
        let (lat, lon) = british_grid(651_409.903, 313_177.270).unwrap();
        assert!((lat - 52.6579786).abs() < 1e-6, "{lat}");
        assert!((lon - 1.7160520).abs() < 1e-6, "{lon}");
    }
}
