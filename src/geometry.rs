use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3(pub f64, pub f64, pub f64);

impl Vec3 {
    pub fn dot(self, other: Self) -> f64 {
        self.0 * other.0 + self.1 * other.1 + self.2 * other.2
    }

    pub fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn cross(self, other: Self) -> Self {
        Self(
            self.1 * other.2 - self.2 * other.1,
            self.2 * other.0 - self.0 * other.2,
            self.0 * other.1 - self.1 * other.0,
        )
    }

    pub fn from_geo(latitude: f64, longitude: f64) -> Self {
        let (sin_lat, cos_lat) = latitude.to_radians().sin_cos();
        let (sin_lon, cos_lon) = longitude.to_radians().sin_cos();
        Self(cos_lat * cos_lon, sin_lat, cos_lat * sin_lon)
    }

    pub fn geo(self) -> (f64, f64) {
        (
            self.1.clamp(-1.0, 1.0).asin().to_degrees(),
            self.2.atan2(self.0).to_degrees(),
        )
    }
}
impl Add for Vec3 {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f64> for Vec3 {
    type Output = Self;
    fn mul(self, b: f64) -> Self {
        Self(self.0 * b, self.1 * b, self.2 * b)
    }
}
impl Div<f64> for Vec3 {
    type Output = Self;
    fn div(self, b: f64) -> Self {
        Self(self.0 / b, self.1 / b, self.2 / b)
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub latitude: f64,
    pub longitude: f64,
    pub zoom: f64,
}

#[cfg(any(target_os = "macos", test))]
impl Default for Camera {
    fn default() -> Self {
        Self {
            latitude: 21.0,
            longitude: 13.0,
            zoom: 1.0,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
impl Camera {
    #[cfg(target_os = "macos")]
    pub(crate) fn rotate(&mut self, dx: f64, dy: f64, radius: f64) {
        self.longitude = (self.longitude - dx * 46.0 / radius + 180.0).rem_euclid(360.0) - 180.0;
        self.latitude = (self.latitude + dy * 46.0 / radius).clamp(-90.0, 90.0);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn zoom(&mut self, factor: f64) {
        self.zoom = (self.zoom * factor).clamp(0.72, 2500.0);
    }

    pub fn basis(self) -> [Vec3; 3] {
        let east = Vec3::from_geo(0.0, self.longitude + 90.0);
        let front = Vec3::from_geo(self.latitude, self.longitude);
        let north = east.cross(front);
        [east, north, front]
    }

    #[cfg(test)]
    pub fn project(self, coordinate: Vec3) -> (f64, f64, f64) {
        let [east, north, front] = self.basis();
        (
            coordinate.dot(east),
            -coordinate.dot(north),
            coordinate.dot(front),
        )
    }

    pub fn unproject(self, x: f64, y: f64) -> Option<Vec3> {
        let depth = 1.0 - x * x - y * y;
        if depth < 0.0 {
            return None;
        }
        let [east, north, front] = self.basis();
        Some(east * x - north * y + front * depth.sqrt())
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn slerp(a: Vec3, b: Vec3, fraction: f64) -> Vec3 {
    let angle = a.dot(b).clamp(-1.0, 1.0).acos();
    if angle.abs() <= 1e-10 {
        return a;
    }
    if angle.sin().abs() <= 1e-10 {
        return if fraction < 0.5 { a } else { b };
    }
    let denominator = angle.sin();
    a * ((1.0 - fraction) * angle).sin() / denominator + b * (fraction * angle).sin() / denominator
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_projection_round_trip() {
        let view = Camera::default();
        let sample = Vec3::from_geo(37.748, 14.999);
        let (x, y, z) = view.project(sample);
        assert!(y < 0.0 && z > 0.0);
        assert!((view.unproject(x, y).unwrap() - sample).norm() < 1e-10);
    }

    #[test]
    fn rotation_interpolation_stays_on_the_sphere() {
        let a = Vec3::from_geo(31.0, 179.0);
        let b = Vec3::from_geo(31.0, -179.0);
        let middle = slerp(a, b, 0.5);
        assert!((middle.norm() - 1.0).abs() < 1e-12);
        assert!((middle.geo().1.abs() - 180.0).abs() < 1e-7);
    }
}
