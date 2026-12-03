//! General ellipsoidal CRS transformations, 7-parameter Helmert datum shifts,
//! NTv2/OSTN15 grids, embedded EPSG registry, and angular notation parsing.

#[path = "ntv2.rs"]
mod ntv2;
#[path = "ostn15.rs"]
mod ostn15;

use crate::{
    experiment::{field, fields, label},
    json::Value,
    packs::age_table,
    research::{bounded, count, receipt},
};
use std::{f64::consts::PI, path::Path};

pub(crate) const FORMAT: &str = "palikoi-coordinate-conversion/1";
const WEB_MERCATOR_MAX_LAT_DEG: f64 = 85.051_128_779_806_59;

/// Reference ellipsoid defined by semi-major axis (m) and inverse flattening.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipsoid {
    pub name: &'static str,
    pub a: f64,
    pub inv_f: f64,
}

pub const WGS84: Ellipsoid = Ellipsoid {
    name: "WGS84",
    a: 6_378_137.0,
    inv_f: 298.257_223_563,
};
pub const GRS80: Ellipsoid = Ellipsoid {
    name: "GRS80",
    a: 6_378_137.0,
    inv_f: 298.257_222_101,
};
pub const AIRY_1830: Ellipsoid = Ellipsoid {
    name: "Airy1830",
    a: 6_377_563.396,
    inv_f: 299.324_964_6,
};
pub const CLARKE_1866: Ellipsoid = Ellipsoid {
    name: "Clarke1866",
    a: 6_378_206.4,
    inv_f: 294.978_698_213_898_2,
};

impl Ellipsoid {
    fn f(self) -> f64 {
        1.0 / self.inv_f
    }

    fn b(self) -> f64 {
        self.a * (1.0 - self.f())
    }

    fn e2(self) -> f64 {
        let f = self.f();
        f * (2.0 - f)
    }

    fn parse(value: &Value) -> Result<Self, String> {
        if let Some(name) = value.text() {
            return match name.to_ascii_uppercase().as_str() {
                "WGS84" | "WGS_84" => Ok(WGS84),
                "GRS80" | "GRS_1980" => Ok(GRS80),
                "AIRY1830" | "AIRY_1830" | "AIRY" => Ok(AIRY_1830),
                "CLARKE1866" | "CLARKE_1866" => Ok(CLARKE_1866),
                _ => Err(format!("Unsupported ellipsoid {name}.")),
            };
        }
        fields(value, "custom ellipsoid", &["a_m", "inv_f"])?;
        let a = bounded(value, "a_m", 100_000.0, 100_000_000.0)?;
        let inv_f = bounded(value, "inv_f", 10.0, 1e12)?;
        Ok(Self {
            name: "Custom",
            a,
            inv_f,
        })
    }
}

/// Rotation sign convention for 7-parameter Helmert / Bursa-Wolf transforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelmertConvention {
    /// EPSG method 9606 / 1033 (Ordnance Survey, ITRF -> national datums).
    PositionVector,
    /// EPSG method 9607 / 1032 (opposite rotation sign).
    CoordinateFrame,
}

/// Seven-parameter Bursa-Wolf / Helmert geocentric datum shift to WGS84.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Helmert7 {
    pub dx_m: f64,
    pub dy_m: f64,
    pub dz_m: f64,
    pub rx_arcsec: f64,
    pub ry_arcsec: f64,
    pub rz_arcsec: f64,
    pub ds_ppm: f64,
    pub convention: HelmertConvention,
}

pub const OSGB36_TO_WGS84: Helmert7 = Helmert7 {
    dx_m: 446.448,
    dy_m: -125.157,
    dz_m: 542.060,
    rx_arcsec: 0.1502,
    ry_arcsec: 0.2470,
    rz_arcsec: 0.8421,
    ds_ppm: -20.4894,
    convention: HelmertConvention::PositionVector,
};

pub const NAD27_CONUS_TO_WGS84: Helmert7 = Helmert7 {
    dx_m: -8.0,
    dy_m: 160.0,
    dz_m: 176.0,
    rx_arcsec: 0.0,
    ry_arcsec: 0.0,
    rz_arcsec: 0.0,
    ds_ppm: 0.0,
    convention: HelmertConvention::PositionVector,
};

impl Helmert7 {
    fn parse(value: &Value) -> Result<Self, String> {
        fields(
            value,
            "Helmert 7-parameter transform",
            &[
                "dx_m",
                "dy_m",
                "dz_m",
                "rx_arcsec",
                "ry_arcsec",
                "rz_arcsec",
                "ds_ppm",
                "convention",
            ],
        )?;
        let conv = match value
            .get("convention")
            .and_then(Value::text)
            .unwrap_or("position_vector")
        {
            "position_vector" | "position-vector" => HelmertConvention::PositionVector,
            "coordinate_frame" | "coordinate-frame" => HelmertConvention::CoordinateFrame,
            _ => {
                return Err(
                    "Choose position_vector or coordinate_frame for Helmert convention.".into(),
                );
            }
        };
        let opt_num = |key: &str, lo: f64, hi: f64| -> Result<f64, String> {
            if value.get(key).is_some() {
                bounded(value, key, lo, hi)
            } else {
                Ok(0.0)
            }
        };
        Ok(Self {
            dx_m: bounded(value, "dx_m", -1e6, 1e6)?,
            dy_m: bounded(value, "dy_m", -1e6, 1e6)?,
            dz_m: bounded(value, "dz_m", -1e6, 1e6)?,
            rx_arcsec: opt_num("rx_arcsec", -36000.0, 36000.0)?,
            ry_arcsec: opt_num("ry_arcsec", -36000.0, 36000.0)?,
            rz_arcsec: opt_num("rz_arcsec", -36000.0, 36000.0)?,
            ds_ppm: opt_num("ds_ppm", -1e5, 1e5)?,
            convention: conv,
        })
    }

    fn matrix_and_translation(self) -> ([[f64; 3]; 3], [f64; 3]) {
        let sign = match self.convention {
            HelmertConvention::PositionVector => 1.0,
            HelmertConvention::CoordinateFrame => -1.0,
        };
        let rx = sign * (self.rx_arcsec / 3600.0).to_radians();
        let ry = sign * (self.ry_arcsec / 3600.0).to_radians();
        let rz = sign * (self.rz_arcsec / 3600.0).to_radians();
        let m = 1.0 + self.ds_ppm * 1e-6;
        // Linearized Bursa-Wolf matrix (IOGP EPSG GN 7-2 §2.4.3.2.1):
        // X_t = T + M * [1, -rz, ry; rz, 1, -rx; -ry, rx, 1] * X_s
        let mat = [
            [m, -m * rz, m * ry],
            [m * rz, m, -m * rx],
            [-m * ry, m * rx, m],
        ];
        (mat, [self.dx_m, self.dy_m, self.dz_m])
    }

    pub fn forward_ecef(self, xyz: [f64; 3]) -> [f64; 3] {
        let (a, t) = self.matrix_and_translation();
        [
            t[0] + a[0][0] * xyz[0] + a[0][1] * xyz[1] + a[0][2] * xyz[2],
            t[1] + a[1][0] * xyz[0] + a[1][1] * xyz[1] + a[1][2] * xyz[2],
            t[2] + a[2][0] * xyz[0] + a[2][1] * xyz[1] + a[2][2] * xyz[2],
        ]
    }

    pub fn inverse_ecef(self, xyz: [f64; 3]) -> Result<[f64; 3], String> {
        let (a, t) = self.matrix_and_translation();
        let rhs = [xyz[0] - t[0], xyz[1] - t[1], xyz[2] - t[2]];
        invert_3x3(a, rhs).ok_or_else(|| "Singular Helmert transformation matrix.".into())
    }

    pub fn forward_geodetic(
        self,
        lat_deg: f64,
        lon_deg: f64,
        h_m: f64,
        src: Ellipsoid,
        dst: Ellipsoid,
    ) -> (f64, f64, f64) {
        let ecef_src = geodetic_to_ecef(lat_deg, lon_deg, h_m, src);
        let ecef_dst = self.forward_ecef(ecef_src);
        ecef_to_geodetic(ecef_dst, dst)
    }

    pub fn inverse_geodetic(
        self,
        lat_deg: f64,
        lon_deg: f64,
        h_m: f64,
        src: Ellipsoid,
        dst: Ellipsoid,
    ) -> Result<(f64, f64, f64), String> {
        let ecef_dst = geodetic_to_ecef(lat_deg, lon_deg, h_m, dst);
        let ecef_src = self.inverse_ecef(ecef_dst)?;
        Ok(ecef_to_geodetic(ecef_src, src))
    }
}

fn invert_3x3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let c00 = a[1][1] * a[2][2] - a[1][2] * a[2][1];
    let c01 = -(a[1][0] * a[2][2] - a[1][2] * a[2][0]);
    let c02 = a[1][0] * a[2][1] - a[1][1] * a[2][0];
    let det = a[0][0] * c00 + a[0][1] * c01 + a[0][2] * c02;
    if !det.is_finite() || det.abs() < 1e-18 {
        return None;
    }
    let c10 = -(a[0][1] * a[2][2] - a[0][2] * a[2][1]);
    let c11 = a[0][0] * a[2][2] - a[0][2] * a[2][0];
    let c12 = -(a[0][0] * a[2][1] - a[0][1] * a[2][0]);
    let c20 = a[0][1] * a[1][2] - a[0][2] * a[1][1];
    let c21 = -(a[0][0] * a[1][2] - a[0][2] * a[1][0]);
    let c22 = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    Some([
        (c00 * b[0] + c10 * b[1] + c20 * b[2]) / det,
        (c01 * b[0] + c11 * b[1] + c21 * b[2]) / det,
        (c02 * b[0] + c12 * b[1] + c22 * b[2]) / det,
    ])
}

pub fn geodetic_to_ecef(lat_deg: f64, lon_deg: f64, h_m: f64, ellipsoid: Ellipsoid) -> [f64; 3] {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let e2 = ellipsoid.e2();
    let (sin_lat, cos_lat) = lat.sin_cos();
    let (sin_lon, cos_lon) = lon.sin_cos();
    let nu = ellipsoid.a / (1.0 - e2 * sin_lat * sin_lat).sqrt();
    [
        (nu + h_m) * cos_lat * cos_lon,
        (nu + h_m) * cos_lat * sin_lon,
        (nu * (1.0 - e2) + h_m) * sin_lat,
    ]
}

pub fn ecef_to_geodetic(xyz: [f64; 3], ellipsoid: Ellipsoid) -> (f64, f64, f64) {
    let [x, y, z] = xyz;
    let p = x.hypot(y);
    let e2 = ellipsoid.e2();
    if p < 1e-12 {
        let lat_deg = if z >= 0.0 { 90.0 } else { -90.0 };
        let h_m = z.abs() - ellipsoid.b();
        return (lat_deg, 0.0, h_m);
    }
    let mut lat = z.atan2(p * (1.0 - e2));
    for _ in 0..10 {
        let sin_lat = lat.sin();
        let nu = ellipsoid.a / (1.0 - e2 * sin_lat * sin_lat).sqrt();
        let next = (z + e2 * nu * sin_lat).atan2(p);
        if (next - lat).abs() < 1e-14 {
            lat = next;
            break;
        }
        lat = next;
    }
    let (sin_lat, cos_lat) = lat.sin_cos();
    let nu = ellipsoid.a / (1.0 - e2 * sin_lat * sin_lat).sqrt();
    let h_m = if cos_lat.abs() > 1e-6 {
        p / cos_lat - nu
    } else {
        z / sin_lat - nu * (1.0 - e2)
    };
    (lat.to_degrees(), y.atan2(x).to_degrees(), h_m)
}

/// Supported map projections.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Geographic,
    Lcc1Sp {
        lat0_deg: f64,
        lon0_deg: f64,
        k0: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    Lcc2Sp {
        lat0_deg: f64,
        lon0_deg: f64,
        lat1_deg: f64,
        lat2_deg: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    AlbersEqualArea {
        lat0_deg: f64,
        lon0_deg: f64,
        lat1_deg: f64,
        lat2_deg: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    TransverseMercator {
        lat0_deg: f64,
        lon0_deg: f64,
        k0: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    PolarStereographicVariantA {
        north: bool,
        lon0_deg: f64,
        k0: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    PolarStereographicVariantB {
        north: bool,
        lat_ts_deg: f64,
        lon0_deg: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
    WebMercator {
        lon0_deg: f64,
        false_easting_m: f64,
        false_northing_m: f64,
    },
}

/// Complete CRS specification combining ellipsoid, projection, and optional datum shift.
#[derive(Clone, Debug, PartialEq)]
pub struct CrsDefinition {
    pub epsg: Option<u32>,
    pub name: String,
    pub datum: String,
    pub ellipsoid: Ellipsoid,
    pub projection: Projection,
    pub to_wgs84: Option<Helmert7>,
}

fn wrap_lon_rad(dlam: f64) -> f64 {
    let mut x = (dlam + PI) % (2.0 * PI);
    if x < 0.0 {
        x += 2.0 * PI;
    }
    x - PI
}

fn wrap_lon_deg(lon: f64) -> f64 {
    let mut x = (lon + 180.0) % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    let wrapped = x - 180.0;
    if wrapped == -180.0 && lon > 0.0 {
        180.0
    } else {
        wrapped
    }
}

fn lcc_m(phi: f64, e2: f64) -> f64 {
    let s = phi.sin();
    phi.cos() / (1.0 - e2 * s * s).sqrt()
}

fn lcc_t(phi: f64, e: f64) -> f64 {
    let es = e * phi.sin();
    let ratio = ((1.0 - es) / (1.0 + es)).powf(0.5 * e);
    (PI / 4.0 - 0.5 * phi).tan() / ratio
}

fn lcc_inverse_phi(t: f64, e: f64) -> Result<f64, String> {
    let mut phi = PI / 2.0 - 2.0 * t.atan();
    for _ in 0..16 {
        let es = e * phi.sin();
        let next = PI / 2.0 - 2.0 * (t * ((1.0 - es) / (1.0 + es)).powf(0.5 * e)).atan();
        if (next - phi).abs() < 1e-14 {
            return Ok(next);
        }
        phi = next;
    }
    Err("Lambert Conformal Conic inverse latitude failed to converge.".into())
}

fn albers_q(phi: f64, e: f64, e2: f64) -> f64 {
    let s = phi.sin();
    if e < 1e-12 {
        return 2.0 * s;
    }
    let es = e * s;
    (1.0 - e2) * (s / (1.0 - es * es) - (1.0 / (2.0 * e)) * ((1.0 - es) / (1.0 + es)).ln())
}

fn albers_inverse_phi(q_target: f64, e: f64, e2: f64) -> Result<f64, String> {
    let q_pole = albers_q(PI / 2.0, e, e2);
    if q_target.abs() >= q_pole {
        return Ok(if q_target >= 0.0 { PI / 2.0 } else { -PI / 2.0 });
    }
    let mut phi = (q_target / q_pole).clamp(-1.0, 1.0).asin();
    for _ in 0..16 {
        let (s, c) = phi.sin_cos();
        let denom = 1.0 - e2 * s * s;
        let q = albers_q(phi, e, e2);
        let dq_dphi = 2.0 * (1.0 - e2) * c / (denom * denom);
        if dq_dphi.abs() < 1e-15 {
            break;
        }
        let dphi = (q_target - q) / dq_dphi;
        phi += dphi;
        if dphi.abs() < 1e-14 {
            return Ok(phi);
        }
    }
    Err("Albers Equal Area inverse latitude failed to converge.".into())
}

fn tm_kruger_coeffs(f: f64) -> (f64, [f64; 4], [f64; 4]) {
    let n = f / (2.0 - f);
    let n2 = n * n;
    let n3 = n2 * n;
    let n4 = n3 * n;
    let b_norm = (1.0 + n2 / 4.0 + n4 / 64.0) / (1.0 + n);
    let h = [
        n / 2.0 - 2.0 / 3.0 * n2 + 5.0 / 16.0 * n3 + 41.0 / 180.0 * n4,
        13.0 / 48.0 * n2 - 3.0 / 5.0 * n3 + 557.0 / 1440.0 * n4,
        61.0 / 240.0 * n3 - 103.0 / 140.0 * n4,
        49_561.0 / 161_280.0 * n4,
    ];
    let hp = [
        n / 2.0 - 2.0 / 3.0 * n2 + 37.0 / 96.0 * n3 - 1.0 / 360.0 * n4,
        1.0 / 48.0 * n2 + 1.0 / 15.0 * n3 - 437.0 / 1440.0 * n4,
        17.0 / 480.0 * n3 - 37.0 / 840.0 * n4,
        4_397.0 / 161_280.0 * n4,
    ];
    (b_norm, h, hp)
}

fn tm_meridian_xi(lat_rad: f64, e: f64, h: [f64; 4]) -> f64 {
    if lat_rad.abs() < 1e-15 {
        return 0.0;
    }
    let q = lat_rad.tan().asinh() - e * (e * lat_rad.sin()).atanh();
    let xi0 = q.sinh().atan();
    let mut xi = xi0;
    for (idx, &coeff) in h.iter().enumerate() {
        let m = 2.0 * (idx + 1) as f64;
        xi += coeff * (m * xi0).sin();
    }
    xi
}

fn polar_t(phi: f64, e: f64, north: bool) -> f64 {
    let s = if north { 1.0 } else { -1.0 };
    let phi_s = s * phi;
    let es = e * phi_s.sin();
    (PI / 4.0 - 0.5 * phi_s).tan() / ((1.0 - es) / (1.0 + es)).powf(0.5 * e)
}

fn polar_k0_denom(e: f64) -> f64 {
    ((1.0 + e).powf(1.0 + e) * (1.0 - e).powf(1.0 - e)).sqrt()
}

/// Project geodetic `(lat_deg, lon_deg)` on `ellipsoid` to `(easting_m, northing_m)`.
pub fn project_forward(
    lat_deg: f64,
    lon_deg: f64,
    ellipsoid: Ellipsoid,
    projection: Projection,
) -> Result<(f64, f64), String> {
    if !(-90.0..=90.0).contains(&lat_deg) || !lon_deg.is_finite() {
        return Err("Latitude must be in [-90, 90] and longitude must be finite.".into());
    }
    let a = ellipsoid.a;
    let e2 = ellipsoid.e2();
    let e = e2.sqrt();
    match projection {
        Projection::Geographic => Ok((wrap_lon_deg(lon_deg), lat_deg)),
        Projection::Lcc1Sp {
            lat0_deg,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let n = phi0.sin();
            if n.abs() < 1e-12 {
                return Err("LCC 1SP requires non-equatorial standard parallel.".into());
            }
            let m0 = lcc_m(phi0, e2);
            let t0 = lcc_t(phi0, e);
            let t = lcc_t(phi, e);
            let f_val = m0 / (n * t0.powf(n));
            let rho0 = a * f_val * t0.powf(n) * k0;
            let rho = a * f_val * t.powf(n) * k0;
            let theta = n * dlam;
            Ok((
                false_easting_m + rho * theta.sin(),
                false_northing_m + rho0 - rho * theta.cos(),
            ))
        }
        Projection::Lcc2Sp {
            lat0_deg,
            lon0_deg,
            lat1_deg,
            lat2_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi1 = lat1_deg.to_radians();
            let phi2 = lat2_deg.to_radians();
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let m1 = lcc_m(phi1, e2);
            let m2 = lcc_m(phi2, e2);
            let t0 = lcc_t(phi0, e);
            let t1 = lcc_t(phi1, e);
            let t2 = lcc_t(phi2, e);
            let t = lcc_t(phi, e);
            let n = if (phi1 - phi2).abs() < 1e-12 {
                phi1.sin()
            } else {
                (m1.ln() - m2.ln()) / (t1.ln() - t2.ln())
            };
            if n.abs() < 1e-12 {
                return Err("LCC 2SP parallels produce zero cone constant.".into());
            }
            let f_val = m1 / (n * t1.powf(n));
            let rho0 = a * f_val * t0.powf(n);
            let rho = a * f_val * t.powf(n);
            let theta = n * dlam;
            Ok((
                false_easting_m + rho * theta.sin(),
                false_northing_m + rho0 - rho * theta.cos(),
            ))
        }
        Projection::AlbersEqualArea {
            lat0_deg,
            lon0_deg,
            lat1_deg,
            lat2_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi1 = lat1_deg.to_radians();
            let phi2 = lat2_deg.to_radians();
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let m1 = lcc_m(phi1, e2);
            let m2 = lcc_m(phi2, e2);
            let q0 = albers_q(phi0, e, e2);
            let q1 = albers_q(phi1, e, e2);
            let q2 = albers_q(phi2, e, e2);
            let q = albers_q(phi, e, e2);
            let n = if (phi1 - phi2).abs() < 1e-12 {
                phi1.sin()
            } else {
                (m1 * m1 - m2 * m2) / (q2 - q1)
            };
            if n.abs() < 1e-12 {
                return Err("Albers parallels produce zero cone constant.".into());
            }
            let c = m1 * m1 + n * q1;
            let rho0 = a * (c - n * q0).max(0.0).sqrt() / n;
            let rho = a * (c - n * q).max(0.0).sqrt() / n;
            let theta = n * dlam;
            Ok((
                false_easting_m + rho * theta.sin(),
                false_northing_m + rho0 - rho * theta.cos(),
            ))
        }
        Projection::TransverseMercator {
            lat0_deg,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let (b_norm, h, _) = tm_kruger_coeffs(ellipsoid.f());
            let big_b = a * b_norm;
            let m0 = big_b * tm_meridian_xi(phi0, e, h);
            let q = phi.tan().asinh() - e * (e * phi.sin()).atanh();
            let q_sinh = q.sinh();
            let (dlam_s, dlam_c) = dlam.sin_cos();
            let xi0 = q_sinh.atan2(dlam_c);
            let eta0 = (dlam_s / q_sinh.hypot(dlam_c)).asinh();
            let mut xi = xi0;
            let mut eta = eta0;
            for (idx, &coeff) in h.iter().enumerate() {
                let m = 2.0 * (idx + 1) as f64;
                let (s_xi, c_xi) = (m * xi0).sin_cos();
                let s_eta = (m * eta0).sinh();
                let c_eta = (m * eta0).cosh();
                xi += coeff * s_xi * c_eta;
                eta += coeff * c_xi * s_eta;
            }
            Ok((
                false_easting_m + k0 * big_b * eta,
                false_northing_m + k0 * (big_b * xi - m0),
            ))
        }
        Projection::PolarStereographicVariantA {
            north,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let t = polar_t(phi, e, north);
            let rho = 2.0 * a * k0 * t / polar_k0_denom(e);
            let (s_dl, c_dl) = dlam.sin_cos();
            let east = false_easting_m + rho * s_dl;
            let north_m = if north {
                false_northing_m - rho * c_dl
            } else {
                false_northing_m + rho * c_dl
            };
            Ok((east, north_m))
        }
        Projection::PolarStereographicVariantB {
            north,
            lat_ts_deg,
            lon0_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi = lat_deg.to_radians();
            let phi_ts = lat_ts_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            let m_f = lcc_m(phi_ts, e2);
            let t_f = polar_t(phi_ts, e, north);
            if t_f.abs() < 1e-15 {
                return Err(
                    "Polar Stereographic standard parallel cannot be at the pole for Variant B."
                        .into(),
                );
            }
            let t = polar_t(phi, e, north);
            let rho = a * m_f * t / t_f;
            let (s_dl, c_dl) = dlam.sin_cos();
            let east = false_easting_m + rho * s_dl;
            let north_m = if north {
                false_northing_m - rho * c_dl
            } else {
                false_northing_m + rho * c_dl
            };
            Ok((east, north_m))
        }
        Projection::WebMercator {
            lon0_deg,
            false_easting_m,
            false_northing_m,
        } => {
            if lat_deg.abs() > WEB_MERCATOR_MAX_LAT_DEG {
                return Err("Web Mercator latitude must lie within ±85.051129°.".into());
            }
            let phi = lat_deg.to_radians();
            let dlam = wrap_lon_rad((lon_deg - lon0_deg).to_radians());
            Ok((
                false_easting_m + a * dlam,
                false_northing_m + a * (PI / 4.0 + 0.5 * phi).tan().ln(),
            ))
        }
    }
}

/// Inverse-project `(easting_m, northing_m)` on `ellipsoid` to `(lat_deg, lon_deg)`.
pub fn project_inverse(
    easting_m: f64,
    northing_m: f64,
    ellipsoid: Ellipsoid,
    projection: Projection,
) -> Result<(f64, f64), String> {
    if !easting_m.is_finite() || !northing_m.is_finite() {
        return Err("Projected coordinates must be finite.".into());
    }
    let a = ellipsoid.a;
    let e2 = ellipsoid.e2();
    let e = e2.sqrt();
    match projection {
        Projection::Geographic => {
            if !(-90.0..=90.0).contains(&northing_m) {
                return Err("Geographic latitude must lie within [-90, 90].".into());
            }
            Ok((northing_m, wrap_lon_deg(easting_m)))
        }
        Projection::Lcc1Sp {
            lat0_deg,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let n = phi0.sin();
            if n.abs() < 1e-12 {
                return Err("LCC 1SP requires non-equatorial standard parallel.".into());
            }
            let m0 = lcc_m(phi0, e2);
            let t0 = lcc_t(phi0, e);
            let f_val = m0 / (n * t0.powf(n));
            let rho0 = a * f_val * t0.powf(n) * k0;
            let de = easting_m - false_easting_m;
            let dn = rho0 - (northing_m - false_northing_m);
            let sign = n.signum();
            let rho_p = sign * de.hypot(dn);
            let t_p = (rho_p / (a * f_val * k0)).powf(1.0 / n);
            let theta = (sign * de).atan2(sign * dn);
            let phi = lcc_inverse_phi(t_p, e)?;
            let lon = wrap_lon_deg(lon0_deg + (theta / n).to_degrees());
            Ok((phi.to_degrees(), lon))
        }
        Projection::Lcc2Sp {
            lat0_deg,
            lon0_deg,
            lat1_deg,
            lat2_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi1 = lat1_deg.to_radians();
            let phi2 = lat2_deg.to_radians();
            let m1 = lcc_m(phi1, e2);
            let m2 = lcc_m(phi2, e2);
            let t0 = lcc_t(phi0, e);
            let t1 = lcc_t(phi1, e);
            let t2 = lcc_t(phi2, e);
            let n = if (phi1 - phi2).abs() < 1e-12 {
                phi1.sin()
            } else {
                (m1.ln() - m2.ln()) / (t1.ln() - t2.ln())
            };
            if n.abs() < 1e-12 {
                return Err("LCC 2SP parallels produce zero cone constant.".into());
            }
            let f_val = m1 / (n * t1.powf(n));
            let rho0 = a * f_val * t0.powf(n);
            let de = easting_m - false_easting_m;
            let dn = rho0 - (northing_m - false_northing_m);
            let sign = n.signum();
            let rho_p = sign * de.hypot(dn);
            let t_p = (rho_p / (a * f_val)).powf(1.0 / n);
            let theta = (sign * de).atan2(sign * dn);
            let phi = lcc_inverse_phi(t_p, e)?;
            let lon = wrap_lon_deg(lon0_deg + (theta / n).to_degrees());
            Ok((phi.to_degrees(), lon))
        }
        Projection::AlbersEqualArea {
            lat0_deg,
            lon0_deg,
            lat1_deg,
            lat2_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let phi1 = lat1_deg.to_radians();
            let phi2 = lat2_deg.to_radians();
            let m1 = lcc_m(phi1, e2);
            let m2 = lcc_m(phi2, e2);
            let q0 = albers_q(phi0, e, e2);
            let q1 = albers_q(phi1, e, e2);
            let q2 = albers_q(phi2, e, e2);
            let n = if (phi1 - phi2).abs() < 1e-12 {
                phi1.sin()
            } else {
                (m1 * m1 - m2 * m2) / (q2 - q1)
            };
            if n.abs() < 1e-12 {
                return Err("Albers parallels produce zero cone constant.".into());
            }
            let c = m1 * m1 + n * q1;
            let rho0 = a * (c - n * q0).max(0.0).sqrt() / n;
            let de = easting_m - false_easting_m;
            let dn = rho0 - (northing_m - false_northing_m);
            let rho_p = de.hypot(dn);
            let q_p = (c - (rho_p * n / a).powi(2)) / n;
            let sign = n.signum();
            let theta = (sign * de).atan2(sign * dn);
            let phi = albers_inverse_phi(q_p, e, e2)?;
            let lon = wrap_lon_deg(lon0_deg + (theta / n).to_degrees());
            Ok((phi.to_degrees(), lon))
        }
        Projection::TransverseMercator {
            lat0_deg,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let phi0 = lat0_deg.to_radians();
            let (b_norm, h, hp) = tm_kruger_coeffs(ellipsoid.f());
            let big_b = a * b_norm;
            let m0 = big_b * tm_meridian_xi(phi0, e, h);
            let xi = ((northing_m - false_northing_m) / k0 + m0) / big_b;
            let eta = (easting_m - false_easting_m) / (k0 * big_b);
            let mut xi0 = xi;
            let mut eta0 = eta;
            for (idx, &coeff) in hp.iter().enumerate() {
                let m = 2.0 * (idx + 1) as f64;
                let (s_xi, c_xi) = (m * xi).sin_cos();
                let s_eta = (m * eta).sinh();
                let c_eta = (m * eta).cosh();
                xi0 -= coeff * s_xi * c_eta;
                eta0 -= coeff * c_xi * s_eta;
            }
            let beta0 = (xi0.sin() / eta0.cosh()).clamp(-1.0, 1.0).asin();
            let q_p = beta0.tan().asinh();
            let mut q = q_p;
            for _ in 0..10 {
                let next = q_p + e * (e * q.tanh()).atanh();
                if (next - q).abs() < 1e-14 {
                    q = next;
                    break;
                }
                q = next;
            }
            let phi = q.sinh().atan();
            let dlam = eta0.sinh().atan2(xi0.cos());
            Ok((phi.to_degrees(), wrap_lon_deg(lon0_deg + dlam.to_degrees())))
        }
        Projection::PolarStereographicVariantA {
            north,
            lon0_deg,
            k0,
            false_easting_m,
            false_northing_m,
        } => {
            let de = easting_m - false_easting_m;
            let dn = northing_m - false_northing_m;
            let rho = de.hypot(dn);
            let t = rho * polar_k0_denom(e) / (2.0 * a * k0);
            let phi_s = lcc_inverse_phi(t, e)?;
            let phi = if north { phi_s } else { -phi_s };
            let dlam = if rho == 0.0 {
                0.0
            } else if north {
                de.atan2(-dn)
            } else {
                de.atan2(dn)
            };
            Ok((phi.to_degrees(), wrap_lon_deg(lon0_deg + dlam.to_degrees())))
        }
        Projection::PolarStereographicVariantB {
            north,
            lat_ts_deg,
            lon0_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let phi_ts = lat_ts_deg.to_radians();
            let m_f = lcc_m(phi_ts, e2);
            let t_f = polar_t(phi_ts, e, north);
            if t_f.abs() < 1e-15 {
                return Err(
                    "Polar Stereographic standard parallel cannot be at the pole for Variant B."
                        .into(),
                );
            }
            let de = easting_m - false_easting_m;
            let dn = northing_m - false_northing_m;
            let rho = de.hypot(dn);
            let t = rho * t_f / (a * m_f);
            let phi_s = lcc_inverse_phi(t, e)?;
            let phi = if north { phi_s } else { -phi_s };
            let dlam = if rho == 0.0 {
                0.0
            } else if north {
                de.atan2(-dn)
            } else {
                de.atan2(dn)
            };
            Ok((phi.to_degrees(), wrap_lon_deg(lon0_deg + dlam.to_degrees())))
        }
        Projection::WebMercator {
            lon0_deg,
            false_easting_m,
            false_northing_m,
        } => {
            let lon = wrap_lon_deg(lon0_deg + ((easting_m - false_easting_m) / a).to_degrees());
            let lat =
                (PI / 2.0 - 2.0 * (-(northing_m - false_northing_m) / a).exp().atan()).to_degrees();
            if !(-90.0..=90.0).contains(&lat) {
                return Err("Web Mercator inverse latitude out of range.".into());
            }
            Ok((lat, lon))
        }
    }
}

/// Embedded offline EPSG CRS registry covering major geological surveys & global projections.
pub fn lookup_epsg(code: u32) -> Option<CrsDefinition> {
    let crs = |name: &str, datum: &str, ellipsoid, projection, to_wgs84| CrsDefinition {
        epsg: Some(code),
        name: name.into(),
        datum: datum.into(),
        ellipsoid,
        projection,
        to_wgs84,
    };
    match code {
        4326 => Some(crs("WGS 84", "WGS84", WGS84, Projection::Geographic, None)),
        4269 => Some(crs("NAD83", "NAD83", GRS80, Projection::Geographic, None)),
        4267 => Some(crs(
            "NAD27",
            "NAD27",
            CLARKE_1866,
            Projection::Geographic,
            Some(NAD27_CONUS_TO_WGS84),
        )),
        4258 => Some(crs("ETRS89", "ETRS89", GRS80, Projection::Geographic, None)),
        4277 => Some(crs(
            "OSGB36",
            "OSGB36",
            AIRY_1830,
            Projection::Geographic,
            Some(OSGB36_TO_WGS84),
        )),
        4283 => Some(crs("GDA94", "GDA94", GRS80, Projection::Geographic, None)),
        7844 => Some(crs(
            "GDA2020",
            "GDA2020",
            GRS80,
            Projection::Geographic,
            None,
        )),
        4167 => Some(crs(
            "NZGD2000",
            "NZGD2000",
            GRS80,
            Projection::Geographic,
            None,
        )),
        4171 => Some(crs("RGF93", "RGF93", GRS80, Projection::Geographic, None)),
        4612 => Some(crs(
            "JGD2000",
            "JGD2000",
            GRS80,
            Projection::Geographic,
            None,
        )),
        6668 => Some(crs(
            "JGD2011",
            "JGD2011",
            GRS80,
            Projection::Geographic,
            None,
        )),
        3857 => Some(crs(
            "WGS 84 / Pseudo-Mercator",
            "WGS84",
            WGS84,
            Projection::WebMercator {
                lon0_deg: 0.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        32601..=32660 => {
            let zone = code - 32600;
            Some(crs(
                &format!("WGS 84 / UTM zone {zone}N"),
                "WGS84",
                WGS84,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 0.0,
                },
                None,
            ))
        }
        32701..=32760 => {
            let zone = code - 32700;
            Some(crs(
                &format!("WGS 84 / UTM zone {zone}S"),
                "WGS84",
                WGS84,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 10_000_000.0,
                },
                None,
            ))
        }
        26901..=26923 => {
            let zone = code - 26900;
            Some(crs(
                &format!("NAD83 / UTM zone {zone}N"),
                "NAD83",
                GRS80,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 0.0,
                },
                None,
            ))
        }
        26701..=26722 => {
            let zone = code - 26700;
            Some(crs(
                &format!("NAD27 / UTM zone {zone}N"),
                "NAD27",
                CLARKE_1866,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 0.0,
                },
                Some(NAD27_CONUS_TO_WGS84),
            ))
        }
        25828..=25838 => {
            let zone = code - 25800;
            Some(crs(
                &format!("ETRS89 / UTM zone {zone}N"),
                "ETRS89",
                GRS80,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 0.0,
                },
                None,
            ))
        }
        28348..=28358 => {
            let zone = code - 28300;
            Some(crs(
                &format!("GDA94 / MGA zone {zone}"),
                "GDA94",
                GRS80,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 10_000_000.0,
                },
                None,
            ))
        }
        7848..=7858 => {
            let zone = code - 7800;
            Some(crs(
                &format!("GDA2020 / MGA zone {zone}"),
                "GDA2020",
                GRS80,
                Projection::TransverseMercator {
                    lat0_deg: 0.0,
                    lon0_deg: zone as f64 * 6.0 - 183.0,
                    k0: 0.9996,
                    false_easting_m: 500_000.0,
                    false_northing_m: 10_000_000.0,
                },
                None,
            ))
        }
        27700 => Some(crs(
            "OSGB36 / British National Grid",
            "OSGB36",
            AIRY_1830,
            Projection::TransverseMercator {
                lat0_deg: 49.0,
                lon0_deg: -2.0,
                k0: 0.999_601_271_7,
                false_easting_m: 400_000.0,
                false_northing_m: -100_000.0,
            },
            Some(OSGB36_TO_WGS84),
        )),
        2157 => Some(crs(
            "IRENET95 / Irish Transverse Mercator",
            "IRENET95",
            GRS80,
            Projection::TransverseMercator {
                lat0_deg: 53.5,
                lon0_deg: -8.0,
                k0: 0.999_820,
                false_easting_m: 600_000.0,
                false_northing_m: 750_000.0,
            },
            None,
        )),
        2154 => Some(crs(
            "RGF93 v1 / Lambert-93",
            "RGF93",
            GRS80,
            Projection::Lcc2Sp {
                lat0_deg: 46.5,
                lon0_deg: 3.0,
                lat1_deg: 49.0,
                lat2_deg: 44.0,
                false_easting_m: 700_000.0,
                false_northing_m: 6_600_000.0,
            },
            None,
        )),
        3034 => Some(crs(
            "ETRS89-extended / LCC Europe",
            "ETRS89",
            GRS80,
            Projection::Lcc2Sp {
                lat0_deg: 52.0,
                lon0_deg: 10.0,
                lat1_deg: 35.0,
                lat2_deg: 65.0,
                false_easting_m: 4_000_000.0,
                false_northing_m: 2_800_000.0,
            },
            None,
        )),
        3006 => Some(crs(
            "SWEREF99 TM",
            "SWEREF99",
            GRS80,
            Projection::TransverseMercator {
                lat0_deg: 0.0,
                lon0_deg: 15.0,
                k0: 0.9996,
                false_easting_m: 500_000.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3067 => Some(crs(
            "ETRS89 / TM35FIN(E,N)",
            "ETRS89",
            GRS80,
            Projection::TransverseMercator {
                lat0_deg: 0.0,
                lon0_deg: 27.0,
                k0: 0.9996,
                false_easting_m: 500_000.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        2180 => Some(crs(
            "ETRF2000-PL / CS92",
            "ETRF2000-PL",
            GRS80,
            Projection::TransverseMercator {
                lat0_deg: 0.0,
                lon0_deg: 19.0,
                k0: 0.9993,
                false_easting_m: 500_000.0,
                false_northing_m: -5_300_000.0,
            },
            None,
        )),
        2193 => Some(crs(
            "NZGD2000 / New Zealand Transverse Mercator 2000",
            "NZGD2000",
            GRS80,
            Projection::TransverseMercator {
                lat0_deg: 0.0,
                lon0_deg: 173.0,
                k0: 0.9996,
                false_easting_m: 1_600_000.0,
                false_northing_m: 10_000_000.0,
            },
            None,
        )),
        5070 => Some(crs(
            "NAD83 / Conus Albers",
            "NAD83",
            GRS80,
            Projection::AlbersEqualArea {
                lat0_deg: 23.0,
                lon0_deg: -96.0,
                lat1_deg: 29.5,
                lat2_deg: 45.5,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3310 => Some(crs(
            "NAD83 / California Albers",
            "NAD83",
            GRS80,
            Projection::AlbersEqualArea {
                lat0_deg: 0.0,
                lon0_deg: -120.0,
                lat1_deg: 34.0,
                lat2_deg: 40.5,
                false_easting_m: 0.0,
                false_northing_m: -4_000_000.0,
            },
            None,
        )),
        3338 => Some(crs(
            "NAD83 / Alaska Albers",
            "NAD83",
            GRS80,
            Projection::AlbersEqualArea {
                lat0_deg: 50.0,
                lon0_deg: -154.0,
                lat1_deg: 55.0,
                lat2_deg: 65.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3978 => Some(crs(
            "NAD83 / Canada Atlas Lambert",
            "NAD83",
            GRS80,
            Projection::Lcc2Sp {
                lat0_deg: 49.0,
                lon0_deg: -95.0,
                lat1_deg: 49.0,
                lat2_deg: 77.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3979 => Some(crs(
            "NAD83(CSRS) / Canada Atlas Lambert",
            "NAD83(CSRS)",
            GRS80,
            Projection::Lcc2Sp {
                lat0_deg: 49.0,
                lon0_deg: -95.0,
                lat1_deg: 49.0,
                lat2_deg: 77.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        32040 => Some(crs(
            "NAD27 / Texas South Central (metres)",
            "NAD27",
            CLARKE_1866,
            Projection::Lcc2Sp {
                lat0_deg: 27.0 + 50.0 / 60.0,
                lon0_deg: -99.0,
                lat1_deg: 28.0 + 23.0 / 60.0,
                lat2_deg: 30.0 + 17.0 / 60.0,
                false_easting_m: 609_601.219_202_438_4,
                false_northing_m: 0.0,
            },
            Some(NAD27_CONUS_TO_WGS84),
        )),
        3577 => Some(crs(
            "GDA94 / Australian Albers",
            "GDA94",
            GRS80,
            Projection::AlbersEqualArea {
                lat0_deg: 0.0,
                lon0_deg: 132.0,
                lat1_deg: -18.0,
                lat2_deg: -36.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        9473 => Some(crs(
            "GDA2020 / Australian Albers",
            "GDA2020",
            GRS80,
            Projection::AlbersEqualArea {
                lat0_deg: 0.0,
                lon0_deg: 132.0,
                lat1_deg: -18.0,
                lat2_deg: -36.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3413 => Some(crs(
            "WGS 84 / NSIDC Sea Ice Polar Stereographic North",
            "WGS84",
            WGS84,
            Projection::PolarStereographicVariantB {
                north: true,
                lat_ts_deg: 70.0,
                lon0_deg: -45.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3031 => Some(crs(
            "WGS 84 / Antarctic Polar Stereographic",
            "WGS84",
            WGS84,
            Projection::PolarStereographicVariantB {
                north: false,
                lat_ts_deg: -71.0,
                lon0_deg: 0.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        3995 => Some(crs(
            "WGS 84 / Arctic Polar Stereographic",
            "WGS84",
            WGS84,
            Projection::PolarStereographicVariantB {
                north: true,
                lat_ts_deg: 71.0,
                lon0_deg: 0.0,
                false_easting_m: 0.0,
                false_northing_m: 0.0,
            },
            None,
        )),
        32661 => Some(crs(
            "WGS 84 / UPS North (N,E)",
            "WGS84",
            WGS84,
            Projection::PolarStereographicVariantA {
                north: true,
                lon0_deg: 0.0,
                k0: 0.994,
                false_easting_m: 2_000_000.0,
                false_northing_m: 2_000_000.0,
            },
            None,
        )),
        32761 => Some(crs(
            "WGS 84 / UPS South (N,E)",
            "WGS84",
            WGS84,
            Projection::PolarStereographicVariantA {
                north: false,
                lon0_deg: 0.0,
                k0: 0.994,
                false_easting_m: 2_000_000.0,
                false_northing_m: 2_000_000.0,
            },
            None,
        )),
        _ => None,
    }
}

impl CrsDefinition {
    fn parse(value: &Value) -> Result<Self, String> {
        fields(
            value,
            "custom CRS definition",
            &[
                "epsg",
                "name",
                "datum",
                "projection",
                "ellipsoid",
                "lat0_deg",
                "lon0_deg",
                "lat1_deg",
                "lat2_deg",
                "lat_ts_deg",
                "k0",
                "north",
                "false_easting_m",
                "false_northing_m",
                "to_wgs84_helmert",
            ],
        )?;
        let epsg = value
            .get("epsg")
            .and_then(Value::u64)
            .and_then(|v| u32::try_from(v).ok());
        let name = value
            .get("name")
            .and_then(Value::text)
            .unwrap_or("Custom CRS")
            .to_owned();
        let ellipsoid = value
            .get("ellipsoid")
            .map(Ellipsoid::parse)
            .transpose()?
            .unwrap_or(WGS84);
        let datum = value
            .get("datum")
            .and_then(Value::text)
            .unwrap_or(ellipsoid.name)
            .to_owned();
        let to_wgs84 = value
            .get("to_wgs84_helmert")
            .map(Helmert7::parse)
            .transpose()?;
        let opt = |key: &str, default: f64, lo: f64, hi: f64| -> Result<f64, String> {
            if value.get(key).is_some() {
                bounded(value, key, lo, hi)
            } else {
                Ok(default)
            }
        };
        let fe = opt("false_easting_m", 0.0, -1e9, 1e9)?;
        let fn_m = opt("false_northing_m", 0.0, -1e9, 1e9)?;
        let proj = match label(value, "projection")? {
            "geographic" => Projection::Geographic,
            "lcc_1sp" => Projection::Lcc1Sp {
                lat0_deg: bounded(value, "lat0_deg", -89.9999, 89.9999)?,
                lon0_deg: opt("lon0_deg", 0.0, -180.0, 180.0)?,
                k0: opt("k0", 1.0, 0.5, 2.0)?,
                false_easting_m: fe,
                false_northing_m: fn_m,
            },
            "lcc_2sp" => Projection::Lcc2Sp {
                lat0_deg: opt("lat0_deg", 0.0, -90.0, 90.0)?,
                lon0_deg: opt("lon0_deg", 0.0, -180.0, 180.0)?,
                lat1_deg: bounded(value, "lat1_deg", -89.9999, 89.9999)?,
                lat2_deg: bounded(value, "lat2_deg", -89.9999, 89.9999)?,
                false_easting_m: fe,
                false_northing_m: fn_m,
            },
            "albers" | "albers_equal_area" => Projection::AlbersEqualArea {
                lat0_deg: opt("lat0_deg", 0.0, -90.0, 90.0)?,
                lon0_deg: opt("lon0_deg", 0.0, -180.0, 180.0)?,
                lat1_deg: bounded(value, "lat1_deg", -89.9999, 89.9999)?,
                lat2_deg: bounded(value, "lat2_deg", -89.9999, 89.9999)?,
                false_easting_m: fe,
                false_northing_m: fn_m,
            },
            "transverse_mercator" | "tmerc" => Projection::TransverseMercator {
                lat0_deg: opt("lat0_deg", 0.0, -90.0, 90.0)?,
                lon0_deg: opt("lon0_deg", 0.0, -180.0, 180.0)?,
                k0: opt("k0", 1.0, 0.5, 2.0)?,
                false_easting_m: fe,
                false_northing_m: fn_m,
            },
            "polar_stereographic" | "stere" => {
                let north = value
                    .get("north")
                    .and_then(|v| match v {
                        Value::Bool(b) => Some(*b),
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        value
                            .get("lat0_deg")
                            .and_then(Value::number)
                            .is_none_or(|lat0| lat0 >= 0.0)
                    });
                let lon0_deg = opt("lon0_deg", 0.0, -180.0, 180.0)?;
                if value.get("lat_ts_deg").is_some() {
                    Projection::PolarStereographicVariantB {
                        north,
                        lat_ts_deg: bounded(value, "lat_ts_deg", -89.9999, 89.9999)?,
                        lon0_deg,
                        false_easting_m: fe,
                        false_northing_m: fn_m,
                    }
                } else {
                    Projection::PolarStereographicVariantA {
                        north,
                        lon0_deg,
                        k0: opt("k0", 0.994, 0.5, 2.0)?,
                        false_easting_m: fe,
                        false_northing_m: fn_m,
                    }
                }
            }
            "web_mercator" | "merc" => Projection::WebMercator {
                lon0_deg: opt("lon0_deg", 0.0, -180.0, 180.0)?,
                false_easting_m: fe,
                false_northing_m: fn_m,
            },
            other => return Err(format!("Unsupported projection {other}.")),
        };
        Ok(Self {
            epsg,
            name,
            datum,
            ellipsoid,
            projection: proj,
            to_wgs84,
        })
    }
}

/// Transform `(easting_m, northing_m)` in `crs` to WGS84 `(latitude_deg, longitude_deg)`.
pub fn transform_xy_to_wgs84(
    x: f64,
    y: f64,
    crs: &CrsDefinition,
    helmert_override: Option<Helmert7>,
) -> Result<(f64, f64), String> {
    let (lat, lon) = project_inverse(x, y, crs.ellipsoid, crs.projection)?;
    let shift = helmert_override.or(crs.to_wgs84);
    if let Some(h) = shift {
        let (lat_w, lon_w, _) = h.forward_geodetic(lat, lon, 0.0, crs.ellipsoid, WGS84);
        Ok((lat_w, lon_w))
    } else {
        Ok((lat, lon))
    }
}

/// Transform WGS84 `(latitude_deg, longitude_deg)` into `crs` `(easting_m, northing_m)`.
pub fn transform_wgs84_to_xy(
    lat_deg: f64,
    lon_deg: f64,
    crs: &CrsDefinition,
    helmert_override: Option<Helmert7>,
) -> Result<(f64, f64), String> {
    let shift = helmert_override.or(crs.to_wgs84);
    let (lat_c, lon_c) = if let Some(h) = shift {
        let (lat_s, lon_s, _) = h.inverse_geodetic(lat_deg, lon_deg, 0.0, crs.ellipsoid, WGS84)?;
        (lat_s, lon_s)
    } else {
        (lat_deg, lon_deg)
    };
    project_forward(lat_c, lon_c, crs.ellipsoid, crs.projection)
}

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

fn utm(easting: f64, northing: f64, zone: usize, south: bool, ellipsoid: Ellipsoid) -> (f64, f64) {
    let central = zone as f64 * 6.0 - 183.0;
    let proj = Projection::TransverseMercator {
        lat0_deg: 0.0,
        lon0_deg: central,
        k0: 0.9996,
        false_easting_m: 500_000.0,
        false_northing_m: if south { 10_000_000.0 } else { 0.0 },
    };
    project_inverse(easting, northing, ellipsoid, proj).unwrap_or((f64::NAN, f64::NAN))
}

fn national_grid_inverse(
    easting: f64,
    northing: f64,
    ellipsoid: Ellipsoid,
) -> Result<(f64, f64), String> {
    let proj = Projection::TransverseMercator {
        lat0_deg: 49.0,
        lon0_deg: -2.0,
        k0: 0.999_601_271_7,
        false_easting_m: 400_000.0,
        false_northing_m: -100_000.0,
    };
    let (lat_deg, lon_deg) = project_inverse(easting, northing, ellipsoid, proj)?;
    Ok((lat_deg.to_radians(), lon_deg.to_radians()))
}

fn british_grid(easting: f64, northing: f64) -> Result<(f64, f64), String> {
    let (lat_rad, lon_rad) = national_grid_inverse(easting, northing, AIRY_1830)?;
    let (lat, lon, _) = OSGB36_TO_WGS84.forward_geodetic(
        lat_rad.to_degrees(),
        lon_rad.to_degrees(),
        0.0,
        AIRY_1830,
        WGS84,
    );
    Ok((lat, lon))
}

fn resolve_crs(request: &Value, epsg_key: &str, crs_key: &str) -> Result<CrsDefinition, String> {
    if let Some(crs_val) = request.get(crs_key) {
        return CrsDefinition::parse(crs_val);
    }
    let code = count(request, epsg_key, 1, 1_000_000)? as u32;
    lookup_epsg(code).ok_or_else(|| {
        format!("EPSG:{code} is not in the offline CRS registry; supply {crs_key} parameters.")
    })
}

fn convert_general_crs(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "CRS transformation",
        &[
            "system",
            "epsg",
            "from_epsg",
            "to_epsg",
            "from_crs",
            "to_crs",
            "direction",
            "easting_m",
            "northing_m",
            "latitude_deg",
            "longitude_deg",
            "datum_shift",
            "ntv2",
            "ostn15",
        ],
    )?;

    if let Some(pin) = request.get("ostn15") {
        return ostn15::convert(request, pin);
    }

    let system = label(request, "system")?;
    let (source_crs, target_crs) = if system == "epsg" {
        let code = count(request, "epsg", 1, 1_000_000)? as u32;
        let crs = lookup_epsg(code)
            .ok_or_else(|| format!("EPSG:{code} is not in the offline CRS registry."))?;
        let wgs = lookup_epsg(4326).ok_or("Missing EPSG:4326 definition.")?;
        let dir = request
            .get("direction")
            .and_then(Value::text)
            .unwrap_or("inverse");
        match dir {
            "inverse" => (crs, wgs),
            "forward" => (wgs, crs),
            _ => return Err("Choose forward or inverse for direction.".into()),
        }
    } else {
        let from = resolve_crs(request, "from_epsg", "from_crs")?;
        let to = if request.get("to_epsg").is_some() || request.get("to_crs").is_some() {
            resolve_crs(request, "to_epsg", "to_crs")?
        } else {
            lookup_epsg(4326).ok_or("Missing EPSG:4326 definition.")?
        };
        (from, to)
    };

    let helmert_override = request
        .get("datum_shift")
        .map(Helmert7::parse)
        .transpose()?;

    // Step 1: obtain WGS84 (lat, lon) or source geodetic (lat, lon)
    let (mut lat_wgs, mut lon_wgs) = match source_crs.projection {
        Projection::Geographic => {
            let lat = bounded(request, "latitude_deg", -90.0, 90.0)?;
            let lon = bounded(request, "longitude_deg", -360.0, 360.0)?;
            if let Some(shift) = helmert_override.or(source_crs.to_wgs84) {
                let (lw, lnw, _) =
                    shift.forward_geodetic(lat, lon, 0.0, source_crs.ellipsoid, WGS84);
                (lw, lnw)
            } else {
                (lat, wrap_lon_deg(lon))
            }
        }
        _ => {
            let east = bounded(request, "easting_m", -1e9, 1e9)?;
            let north = bounded(request, "northing_m", -1e9, 1e9)?;
            transform_xy_to_wgs84(east, north, &source_crs, helmert_override)?
        }
    };

    // Optional NTv2 shift grid
    let mut ntv2_info = Value::Null;
    if let Some(ntv2_pin) = request.get("ntv2") {
        fields(ntv2_pin, "NTv2 grid", &["path", "sha256", "inverse"])?;
        let path = Path::new(label(ntv2_pin, "path")?);
        let sha256 = label(ntv2_pin, "sha256")?;
        let inverse = ntv2_pin.get("inverse") == Some(&Value::Bool(true));
        let grid = ntv2::Ntv2Grid::from_pinned_path(path, sha256)?;
        let (src_lat, src_lon) = match source_crs.projection {
            Projection::Geographic => (
                bounded(request, "latitude_deg", -90.0, 90.0)?,
                bounded(request, "longitude_deg", -360.0, 360.0)?,
            ),
            _ => {
                let east = bounded(request, "easting_m", -1e9, 1e9)?;
                let north = bounded(request, "northing_m", -1e9, 1e9)?;
                project_inverse(east, north, source_crs.ellipsoid, source_crs.projection)?
            }
        };
        let shifted = if inverse {
            grid.inverse(src_lat, src_lon)?
        } else {
            grid.forward(src_lat, src_lon)?
        };
        lat_wgs = shifted.latitude_deg;
        lon_wgs = shifted.longitude_deg;
        ntv2_info = Value::object([
            ("grid_sha256", grid.sha256.into()),
            ("system_from", grid.system_from.into()),
            ("system_to", grid.system_to.into()),
            ("subgrid", shifted.subgrid.into()),
            ("lat_accuracy_arcsec", shifted.lat_accuracy_arcsec.into()),
            ("lon_accuracy_arcsec", shifted.lon_accuracy_arcsec.into()),
            ("inverse", Value::Bool(inverse)),
        ]);
    }

    // Step 2: project into target CRS
    let (out_easting, out_northing, out_lat, out_lon) = match target_crs.projection {
        Projection::Geographic => {
            let (lat_t, lon_t) = if let Some(shift) = target_crs.to_wgs84 {
                let (lt, lont, _) =
                    shift.inverse_geodetic(lat_wgs, lon_wgs, 0.0, target_crs.ellipsoid, WGS84)?;
                (lt, lont)
            } else {
                (lat_wgs, lon_wgs)
            };
            (Value::Null, Value::Null, lat_t, lon_t)
        }
        _ => {
            let (e_m, n_m) = transform_wgs84_to_xy(lat_wgs, lon_wgs, &target_crs, None)?;
            (e_m.into(), n_m.into(), lat_wgs, lon_wgs)
        }
    };

    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("latitude_deg", out_lat.into()),
            ("longitude_deg", out_lon.into()),
            ("easting_m", out_easting),
            ("northing_m", out_northing),
            ("datum", target_crs.datum.into()),
            ("source_crs", source_crs.name.into()),
            ("target_crs", target_crs.name.into()),
            ("algorithm", "palikoi-general-crs/v1".into()),
            ("approximate_datum_accuracy_m", Value::Null),
            ("ntv2", ntv2_info),
        ]),
    ))
}

pub(crate) fn convert(request: &Value) -> Result<Value, String> {
    let system = label(request, "system")?;
    if matches!(system, "crs" | "epsg") {
        return convert_general_crs(request);
    }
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
        _ => return Err("Choose geographic, utm, osgb36, crs, or epsg.".into()),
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

    fn assert_roundtrip_under_1um(
        lat_deg: f64,
        lon_deg: f64,
        ellipsoid: Ellipsoid,
        projection: Projection,
        label: &str,
    ) {
        let (e, n) = project_forward(lat_deg, lon_deg, ellipsoid, projection).unwrap();
        let (lat2, lon2) = project_inverse(e, n, ellipsoid, projection).unwrap();
        let (e2, n2) = project_forward(lat2, lon2, ellipsoid, projection).unwrap();
        assert!(
            (e - e2).abs() < 1e-6 && (n - n2).abs() < 1e-6,
            "{label}: roundtrip ({e}, {n}) -> ({lat2}, {lon2}) -> ({e2}, {n2})"
        );
    }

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

    #[test]
    fn lcc_1sp_and_2sp_match_epsg_gn7_2_controls() {
        // IOGP EPSG Guidance Note 7-2 §1.3.1.2 (LCC 1SP, Jamaica 1969 / Clarke 1866 metric)
        // Clarke 1866 exact parameters in GN 7-2: a=6378206.4, 1/f=294.9786982
        let clarke_gn72 = Ellipsoid {
            name: "Clarke1866",
            a: 6_378_206.4,
            inv_f: 294.978_698_2,
        };
        let lcc1 = Projection::Lcc1Sp {
            lat0_deg: 18.0,
            lon0_deg: -77.0,
            k0: 1.0,
            false_easting_m: 250_000.0,
            false_northing_m: 150_000.0,
        };
        let lat_j = 17.0 + 55.0 / 60.0 + 55.80 / 3600.0;
        let lon_j = -(76.0 + 56.0 / 60.0 + 37.26 / 3600.0);
        let (e, n) = project_forward(lat_j, lon_j, clarke_gn72, lcc1).unwrap();
        // GN 7-2 publishes E = 255966.58 m, N = 142493.51 m (rounded to 0.01 m)
        assert!((e - 255_966.58).abs() < 0.01, "LCC 1SP E={e}");
        assert!((n - 142_493.51).abs() < 0.01, "LCC 1SP N={n}");
        assert_roundtrip_under_1um(lat_j, lon_j, clarke_gn72, lcc1, "LCC 1SP");

        // IOGP EPSG Guidance Note 7-2 §1.3.1.1 (LCC 2SP, NAD27 Texas South Central EPSG:32040)
        // US survey foot = 1200 / 3937 m
        let us_ft = 1200.0 / 3937.0;
        let tx = lookup_epsg(32040).unwrap();
        let (e_m, n_m) = project_forward(28.5, -96.0, tx.ellipsoid, tx.projection).unwrap();
        let e_ft = e_m / us_ft;
        let n_ft = n_m / us_ft;
        // GN 7-2 publishes E = 2963503.91 US ft, N = 254759.80 US ft
        assert!((e_ft - 2_963_503.91).abs() < 0.02, "LCC 2SP E_ft={e_ft}");
        assert!((n_ft - 254_759.80).abs() < 0.02, "LCC 2SP N_ft={n_ft}");
        assert_roundtrip_under_1um(28.5, -96.0, tx.ellipsoid, tx.projection, "LCC 2SP TX");

        // RGF93 / Lambert-93 (EPSG:2154) round-trip
        let l93 = lookup_epsg(2154).unwrap();
        assert_roundtrip_under_1um(
            48.858092,
            2.294694,
            l93.ellipsoid,
            l93.projection,
            "EPSG:2154",
        );
    }

    #[test]
    fn albers_matches_snyder_and_survey_controls() {
        // Snyder (1987) Map Projections - A Working Manual, p. 291-292 (Clarke 1866)
        let albers_snyder = Projection::AlbersEqualArea {
            lat0_deg: 23.0,
            lon0_deg: -96.0,
            lat1_deg: 29.5,
            lat2_deg: 45.5,
            false_easting_m: 0.0,
            false_northing_m: 0.0,
        };
        let (e, n) = project_forward(35.0, -75.0, CLARKE_1866, albers_snyder).unwrap();
        assert!((e - 1_885_472.7).abs() < 0.1, "Albers E={e}");
        assert!((n - 1_535_925.0).abs() < 0.1, "Albers N={n}");
        assert_roundtrip_under_1um(35.0, -75.0, CLARKE_1866, albers_snyder, "Snyder Albers");

        // GDA94 Australian Albers (EPSG:3577) & NAD83 Conus Albers (EPSG:5070)
        let au = lookup_epsg(3577).unwrap();
        assert_roundtrip_under_1um(-25.2744, 133.7751, au.ellipsoid, au.projection, "EPSG:3577");
        let conus = lookup_epsg(5070).unwrap();
        assert_roundtrip_under_1um(40.0, -105.0, conus.ellipsoid, conus.projection, "EPSG:5070");
    }

    #[test]
    fn transverse_mercator_polar_stereographic_and_web_mercator_match_epsg_gn7_2() {
        // EPSG GN 7-2 §1.3.5.1 (Transverse Mercator, OSGB36 Airy 1830)
        let bng = lookup_epsg(27700).unwrap();
        let (e, n) = project_forward(50.5, 0.5, bng.ellipsoid, bng.projection).unwrap();
        assert!((e - 577_274.98).abs() < 0.01, "TM E={e}");
        assert!((n - 69_740.49).abs() < 0.01, "TM N={n}");
        assert_roundtrip_under_1um(50.5, 0.5, bng.ellipsoid, bng.projection, "TM BNG");

        // Wide-meridian NZTM2000 (EPSG:2193)
        let nztm = lookup_epsg(2193).unwrap();
        assert_roundtrip_under_1um(
            -41.2865,
            174.7762,
            nztm.ellipsoid,
            nztm.projection,
            "NZTM2000",
        );

        // EPSG GN 7-2 §1.3.7.1 Polar Stereographic Variant A (73°N, 44°E, WGS84 UPS North EPSG:32661)
        let ups_n = lookup_epsg(32661).unwrap();
        let (e, n) = project_forward(73.0, 44.0, ups_n.ellipsoid, ups_n.projection).unwrap();
        assert!((e - 3_320_416.75).abs() < 0.01, "PS-A E={e}");
        assert!((n - 632_668.43).abs() < 0.01, "PS-A N={n}");
        assert_roundtrip_under_1um(73.0, 44.0, ups_n.ellipsoid, ups_n.projection, "PS-A");

        // EPSG GN 7-2 §1.3.7.1 Polar Stereographic Variant B (75°S, 120°E, lat_ts=-71°, lon0=70°, FE=FN=6e6)
        let ps_b = Projection::PolarStereographicVariantB {
            north: false,
            lat_ts_deg: -71.0,
            lon0_deg: 70.0,
            false_easting_m: 6_000_000.0,
            false_northing_m: 6_000_000.0,
        };
        let (e, n) = project_forward(-75.0, 120.0, WGS84, ps_b).unwrap();
        assert!((e - 7_255_380.79).abs() < 0.01, "PS-B E={e}");
        assert!((n - 7_053_389.56).abs() < 0.01, "PS-B N={n}");
        assert_roundtrip_under_1um(-75.0, 120.0, WGS84, ps_b, "PS-B");

        // EPSG GN 7-2 §1.3.3.2 Web Mercator (EPSG:3857)
        let wm = lookup_epsg(3857).unwrap();
        let lat_wm = 24.0 + 22.0 / 60.0 + 54.433 / 3600.0;
        let lon_wm = -(100.0 + 20.0 / 60.0);
        let (e, n) = project_forward(lat_wm, lon_wm, wm.ellipsoid, wm.projection).unwrap();
        assert!((e + 11_169_055.58).abs() < 0.01, "WebMerc E={e}");
        assert!((n - 2_800_000.00).abs() < 0.01, "WebMerc N={n}");
        assert_roundtrip_under_1um(lat_wm, lon_wm, wm.ellipsoid, wm.projection, "EPSG:3857");
    }

    #[test]
    fn helmert_position_vector_and_coordinate_frame_roundtrip() {
        let cf = Helmert7 {
            rx_arcsec: -OSGB36_TO_WGS84.rx_arcsec,
            ry_arcsec: -OSGB36_TO_WGS84.ry_arcsec,
            rz_arcsec: -OSGB36_TO_WGS84.rz_arcsec,
            convention: HelmertConvention::CoordinateFrame,
            ..OSGB36_TO_WGS84
        };
        let (lat_w1, lon_w1, h_w1) =
            OSGB36_TO_WGS84.forward_geodetic(52.6579, 1.7160, 25.0, AIRY_1830, WGS84);
        let (lat_w2, lon_w2, h_w2) = cf.forward_geodetic(52.6579, 1.7160, 25.0, AIRY_1830, WGS84);
        assert!((lat_w1 - lat_w2).abs() < 1e-13);
        assert!((lon_w1 - lon_w2).abs() < 1e-13);
        assert!((h_w1 - h_w2).abs() < 1e-9);

        let (lat_back, lon_back, h_back) = OSGB36_TO_WGS84
            .inverse_geodetic(lat_w1, lon_w1, h_w1, AIRY_1830, WGS84)
            .unwrap();
        assert!((lat_back - 52.6579).abs() < 1e-11);
        assert!((lon_back - 1.7160).abs() < 1e-11);
        assert!((h_back - 25.0).abs() < 1e-6);
    }

    #[test]
    fn general_crs_json_conversion_supports_epsg_and_custom_crs() {
        let req = crate::json::parse(
            r#"{
                "system": "crs",
                "from_epsg": 2154,
                "to_epsg": 32631,
                "easting_m": 652409.0,
                "northing_m": 6862035.0
            }"#,
        )
        .unwrap();
        let res = convert(&req).unwrap();
        let result = res.get("result").unwrap();
        let east = result.get("easting_m").unwrap().number().unwrap();
        let north = result.get("northing_m").unwrap().number().unwrap();
        let back_req = crate::json::parse(&format!(
            r#"{{
                "system": "crs",
                "from_epsg": 32631,
                "to_epsg": 2154,
                "easting_m": {east},
                "northing_m": {north}
            }}"#
        ))
        .unwrap();
        let back = convert(&back_req).unwrap();
        let back_result = back.get("result").unwrap();
        assert!(
            (back_result.get("easting_m").unwrap().number().unwrap() - 652409.0).abs() < 1e-6
                && (back_result.get("northing_m").unwrap().number().unwrap() - 6862035.0).abs()
                    < 1e-6
        );

        let custom_req = crate::json::parse(
            r#"{
                "system": "crs",
                "from_crs": {
                    "name": "Local Albers",
                    "projection": "albers",
                    "ellipsoid": "GRS80",
                    "lat0_deg": 23.0,
                    "lon0_deg": -96.0,
                    "lat1_deg": 29.5,
                    "lat2_deg": 45.5,
                    "false_easting_m": 0.0,
                    "false_northing_m": 0.0
                },
                "easting_m": 1885472.7,
                "northing_m": 1535925.0
            }"#,
        )
        .unwrap();
        let custom_res = convert(&custom_req).unwrap();
        let custom_result = custom_res.get("result").unwrap();
        assert!((custom_result.get("latitude_deg").unwrap().number().unwrap() - 35.0).abs() < 0.01);
    }
}
