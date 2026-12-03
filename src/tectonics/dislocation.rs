//! Okada's finite rectangular half-space solution with forward-mode gradients.

use crate::{
    autodiff::Dual as D,
    experiment::{field, fields, label, list},
    geometry::Vec3,
    json::Value,
    numerics::sin_cos,
    research::{bounded, receipt},
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub(crate) const FORMAT: &str = "palikoi-okada-rectangular-dislocation/1";
type Vector = [D; 3];

struct Fault {
    depth: f64,
    length: [f64; 2],
    width: [f64; 2],
    sin_dip: f64,
    cos_dip: f64,
    slip: [f64; 3],
    alpha: f64,
}

fn angle(numerator: D, denominator: D) -> D {
    let phase = numerator.val.atan2(denominator.val);
    let principal = if phase > FRAC_PI_2 {
        phase - PI
    } else if phase < -FRAC_PI_2 {
        phase + PI
    } else {
        phase
    };
    let norm = numerator.val * numerator.val + denominator.val * denominator.val;
    let slope = if norm > 0.0 {
        (denominator.val * numerator.der - numerator.val * denominator.der) / norm
    } else {
        0.0
    };
    D::new(principal, slope)
}

fn radial_sum(r: D, axial: D, transverse_squared: D) -> D {
    if axial.val < 0.0 {
        transverse_squared / (r - axial)
    } else {
        r + axial
    }
}

struct Corner {
    x: D,
    eta: D,
    q: D,
    r: D,
    y: D,
    depth: D,
    theta: D,
    log_x: D,
    log_eta: D,
    axial_x: D,
    axial_eta: D,
    x32: D,
    eta32: D,
}

impl Corner {
    fn new(x: D, eta: D, q: D, s: f64, c: f64) -> Self {
        let r = (x * x + eta * eta + q * q).sqrt();
        let axis = |a, other| {
            let radial = radial_sum(r, a, other);
            if radial.val <= 0.0 {
                return (-(r - a).ln(), D::from(0.0), D::from(0.0));
            }
            let simple = D::from(1.0) / (r * radial);
            (radial.ln(), simple, (r + radial) * simple * simple / r)
        };
        let (log_x, axial_x, x32) = axis(x, eta * eta + q * q);
        let (log_eta, axial_eta, eta32) = axis(eta, x * x + q * q);
        let mut theta = angle(x * eta, q * r);
        if q.val == 0.0 {
            theta.val = 0.0;
        }
        Self {
            x,
            eta,
            q,
            r,
            y: eta * c + q * s,
            depth: eta * s - q * c,
            theta,
            log_x,
            log_eta,
            axial_x,
            axial_eta,
            x32,
            eta32,
        }
    }

    // The three displacement primitives are Table 6's full-space, free-surface
    // and depth correction. The enclosing rectangle sums their corner values.
    fn full_space(&self, alpha: f64) -> [Vector; 3] {
        let elastic = (1.0 - alpha) * 0.5;
        let radial = alpha * 0.5;
        let qx = self.q * self.axial_x;
        let qe = self.q * self.axial_eta;
        let shared = self.q / self.r * radial;
        let turn = self.theta * 0.5;
        [
            [
                turn + self.x * qe * radial,
                shared,
                self.log_eta * elastic - self.q * qe * radial,
            ],
            [
                shared,
                turn + self.eta * qx * radial,
                self.log_x * elastic - self.q * qx * radial,
            ],
            [
                -self.log_eta * elastic - self.q * qe * radial,
                -self.log_x * elastic - self.q * qx * radial,
                turn - (self.eta * qx + self.x * qe) * radial,
            ],
        ]
    }

    fn free_surface(&self, alpha: f64, s: f64, c: f64) -> [Vector; 3] {
        let rd = radial_sum(self.r, self.depth, self.x * self.x + self.y * self.y);
        let lx = self.x / rd;
        let ly = self.y / rd;
        let log_rd = rd.ln();
        let (i3, i4) = if c == 0.0 {
            (
                (self.eta / rd + ly * self.q / rd - self.log_eta) * 0.5,
                lx * ly * 0.5,
            )
        } else {
            let xq = (self.x * self.x + self.q * self.q).sqrt();
            let angle_x = self.eta * (xq + self.q * c) + xq * (self.r + xq) * s;
            let angle_y = self.x * (self.r + xq) * c;
            let mut a = angle(angle_x, angle_y);
            if self.x.val == 0.0 {
                a.val = 0.0;
            }
            (
                (ly * c - self.log_eta + log_rd * s) / (c * c),
                (lx * (s * c) + a * 2.0) / (c * c),
            )
        };
        let i1 = -lx * c - i4 * s;
        let i2 = log_rd + i3 * s;
        let beta = (1.0 - alpha) / alpha;
        let [strike, dip, opening] = [s * beta, s * c * beta, s * s * beta];
        let qx = self.q * self.axial_x;
        let qe = self.q * self.axial_eta;
        let qr = self.q / self.r;
        [
            [
                -self.x * qe - self.theta - i1 * strike,
                -qr + ly * strike,
                self.q * qe - i2 * strike,
            ],
            [
                -qr + i3 * dip,
                -self.eta * qx - self.theta - lx * dip,
                self.q * qx + i4 * dip,
            ],
            [
                self.q * qe - i3 * opening,
                self.q * qx + lx * opening,
                self.eta * qx + self.x * qe - self.theta - i4 * opening,
            ],
        ]
    }

    fn depth_correction(&self, alpha: f64, s: f64, c: f64, z: D) -> [Vector; 3] {
        let depth = self.depth + z;
        let r3 = self.r * self.r * self.r;
        let q_squared = self.q * self.q;
        let x_eta = self.x * self.axial_eta;
        let q_eta = self.q * self.axial_eta;
        let eta_depth = D::from(s) / r3 - (self.q * c - z) * self.eta32;
        let elastic = 1.0 - alpha;
        let c_r = D::from(c) / self.r;
        let thickness = depth * self.q / r3 * alpha;
        let x_perpendicular = self.axial_x - q_squared * self.x32;
        [
            [
                x_eta * (elastic * c) - self.x * self.q * eta_depth * alpha,
                (c_r + q_eta * (2.0 * s)) * elastic - thickness,
                q_eta * (elastic * c)
                    - (depth * self.eta / r3 - z * self.axial_eta + self.x * self.x * eta_depth)
                        * alpha,
            ],
            [
                c_r * elastic - q_eta * s - thickness,
                self.y * self.axial_x * elastic - depth * self.eta * self.q * self.x32 * alpha,
                -self.depth * self.axial_x - x_eta * s - depth * x_perpendicular * alpha,
            ],
            [
                -(D::from(s) / self.r + q_eta * c) * elastic
                    - (z * self.axial_eta - q_squared * eta_depth) * alpha,
                x_eta * (2.0 * s * elastic) + self.depth * self.axial_x
                    - depth * x_perpendicular * alpha,
                (self.y * self.axial_x + x_eta * c) * elastic
                    + self.q * (depth * self.eta * self.x32 + self.x * eta_depth) * alpha,
            ],
        ]
    }
}

fn weighted(terms: [Vector; 3], slip: [f64; 3]) -> Vector {
    std::array::from_fn(|axis| {
        (0..3).fold(D::from(0.0), |sum, i| {
            sum + terms[i][axis] * (slip[i] / TAU)
        })
    })
}

fn rotate([x, y, z]: Vector, s: f64, c: f64) -> Vector {
    [x, y * c - z * s, y * s + z * c]
}

impl Fault {
    fn displacement(&self, [x, y, z]: Vector) -> Result<Vector, String> {
        let (s, c) = (self.sin_dip, self.cos_dip);
        let xs = self.length.map(|endpoint| x - endpoint);
        let mut result = [D::from(0.0); 3];
        for image in [false, true] {
            let depth = if image {
                -z + self.depth
            } else {
                z + self.depth
            };
            let eta = self.width.map(|endpoint| y * c + depth * s - endpoint);
            let q = y * s - depth * c;
            if q.val.abs() <= 1e-8
                && xs[0].val >= -1e-8
                && xs[1].val <= 1e-8
                && eta[0].val >= -1e-8
                && eta[1].val <= 1e-8
            {
                return Err(
                    "The observation coincides with the dislocation plane inside its finite edges."
                        .into(),
                );
            }
            for (i, x) in xs.into_iter().enumerate() {
                for (j, eta) in eta.into_iter().enumerate() {
                    let corner = Corner::new(x, eta, q, s, c);
                    let a = weighted(corner.full_space(self.alpha), self.slip);
                    let u = if image {
                        let b = weighted(corner.free_surface(self.alpha, s, c), self.slip);
                        let tail =
                            weighted(corner.depth_correction(self.alpha, s, c, z), self.slip);
                        let ab = rotate(std::array::from_fn(|k| a[k] + b[k]), s, c);
                        let depth = rotate(tail, s, c);
                        [
                            ab[0] + z * depth[0],
                            ab[1] + z * depth[1],
                            ab[2] - z * depth[2],
                        ]
                    } else {
                        rotate(a.map(|v| -v), s, c)
                    };
                    let sign = if i == j { 1.0 } else { -1.0 };
                    for k in 0..3 {
                        result[k] = result[k] + u[k] * sign;
                    }
                }
            }
        }
        if result
            .iter()
            .any(|v| !v.val.is_finite() || !v.der.is_finite())
        {
            return Err("The geometry lies at an unresolved elastic singularity.".into());
        }
        Ok(result)
    }
}

fn axes(strike: f64) -> [Vec3; 3] {
    let (s, c) = sin_cos(strike);
    [Vec3(s, c, 0.0), Vec3(-c, s, 0.0), Vec3(0.0, 0.0, 1.0)]
}

fn split(v: Vec3) -> [f64; 3] {
    [v.0, v.1, v.2]
}

#[derive(Clone, Copy)]
pub(crate) struct PatchGeometry {
    pub(crate) center_east_m: f64,
    pub(crate) center_north_m: f64,
    pub(crate) strike_deg: f64,
    pub(crate) dip_deg: f64,
    pub(crate) top_depth_m: f64,
    pub(crate) length_m: f64,
    pub(crate) width_m: f64,
}

pub(crate) fn displacement_at(
    patch: &PatchGeometry,
    slip: [f64; 3],
    nu: f64,
    station: [f64; 3],
) -> Result<[f64; 3], String> {
    let basis = axes(patch.strike_deg.to_radians());
    let (sin_dip, cos_dip) = sin_cos(patch.dip_deg.to_radians());
    let alpha = 1.0 / (2.0 * (1.0 - nu));
    let fault = Fault {
        depth: patch.top_depth_m,
        length: [-0.5 * patch.length_m, 0.5 * patch.length_m],
        width: [-patch.width_m, 0.0],
        sin_dip,
        cos_dip: if cos_dip.abs() < 1e-8 { 0.0 } else { cos_dip },
        slip,
        alpha,
    };
    let pos = Vec3(
        station[0] - patch.center_east_m,
        station[1] - patch.center_north_m,
        station[2],
    );
    let local = basis.map(|axis| axis.dot(pos));
    let state = std::array::from_fn(|k| D::new(local[k], 0.0));
    let result = fault.displacement(state)?;
    let mut out = [0.0; 3];
    for (component, slot) in out.iter_mut().enumerate() {
        *slot = (0..3)
            .map(|k| split(basis[k])[component] * result[k].val)
            .sum();
    }
    Ok(out)
}
fn vector(values: [f64; 3]) -> Value {
    Value::Array(values.into_iter().map(Value::from).collect())
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "rectangular dislocation",
        &[
            "source",
            "fault",
            "poisson_ratio",
            "shear_modulus_gpa",
            "stations",
        ],
    )?;
    label(request, "source")?;
    let nu = bounded(request, "poisson_ratio", 0.01, 0.49)?;
    let mu = bounded(request, "shear_modulus_gpa", 0.1, 200.0)? * 1000.0;
    let lambda = 2.0 * mu * nu / (1.0 - 2.0 * nu);
    let input = field(request, "fault")?;
    fields(
        input,
        "fault top midpoint",
        &[
            "strike_deg",
            "dip_deg",
            "top_depth_m",
            "length_m",
            "width_m",
            "strike_slip_m",
            "reverse_slip_m",
            "opening_m",
        ],
    )?;
    let length = bounded(input, "length_m", 1.0, 1e6)?;
    let basis = axes(bounded(input, "strike_deg", 0.0, 360.0)?.to_radians());
    let (sin_dip, cos_dip) = sin_cos(bounded(input, "dip_deg", 0.01, 90.0)?.to_radians());
    let slip = [
        bounded(input, "strike_slip_m", -500.0, 500.0)?,
        bounded(input, "reverse_slip_m", -500.0, 500.0)?,
        bounded(input, "opening_m", -500.0, 500.0)?,
    ];
    let fault = Fault {
        depth: bounded(input, "top_depth_m", 0.0, 700_000.0)?,
        length: [-0.5 * length, 0.5 * length],
        width: [-bounded(input, "width_m", 1.0, 1e6)?, 0.0],
        sin_dip,
        cos_dip: if cos_dip.abs() < 1e-8 { 0.0 } else { cos_dip },
        slip,
        alpha: (lambda + mu) / (lambda + 2.0 * mu),
    };
    let mut output = Vec::new();
    for row in list(field(request, "stations")?, "observation stations", 1, 4096)? {
        fields(
            row,
            "station",
            &["id", "east_m", "north_m", "up_m", "receiver"],
        )?;
        let position = Vec3(
            bounded(row, "east_m", -1e7, 1e7)?,
            bounded(row, "north_m", -1e7, 1e7)?,
            bounded(row, "up_m", -1e6, 0.0)?,
        );
        let local = basis.map(|axis| axis.dot(position));
        let mut displacement = [0.0; 3];
        let mut gradient_by_axis = [[0.0; 3]; 3];
        for (world_axis, gradient) in gradient_by_axis.iter_mut().enumerate() {
            let state = std::array::from_fn(|k| D::new(local[k], split(basis[k])[world_axis]));
            let result = fault.displacement(state)?;
            for component in 0..3 {
                gradient[component] = (0..3)
                    .map(|k| split(basis[k])[component] * result[k].der)
                    .sum();
                displacement[component] = (0..3)
                    .map(|k| split(basis[k])[component] * result[k].val)
                    .sum();
            }
        }
        let jacobian: [[f64; 3]; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| gradient_by_axis[j][i]));
        let strain: [[f64; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| 0.5 * (jacobian[i][j] + jacobian[j][i]))
        });
        let dilatation = strain[0][0] + strain[1][1] + strain[2][2];
        let stress: [[f64; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                2.0 * mu * strain[i][j] + if i == j { lambda * dilatation } else { 0.0 }
            })
        });
        let receiver = if let Some(spec) = row.get("receiver") {
            fields(
                spec,
                "receiver plane",
                &["strike_deg", "dip_deg", "rake_deg", "effective_friction"],
            )?;
            let [along, left, up] = axes(bounded(spec, "strike_deg", 0.0, 360.0)?.to_radians());
            let (s, c) = sin_cos(bounded(spec, "dip_deg", 0.0, 90.0)?.to_radians());
            let (rake_s, rake_c) = sin_cos(bounded(spec, "rake_deg", -180.0, 180.0)?.to_radians());
            let normal = up * c - left * s;
            let slip = along * rake_c + (left * c + up * s) * rake_s;
            let traction = stress
                .map(|components| Vec3(components[0], components[1], components[2]).dot(normal));
            let traction = Vec3(traction[0], traction[1], traction[2]);
            let shear = traction.dot(slip);
            let tensile = traction.dot(normal);
            let friction = bounded(spec, "effective_friction", 0.0, 1.5)?;
            Value::object([
                ("resolved_shear_change_mpa", shear.into()),
                ("unclamping_normal_change_mpa", tensile.into()),
                (
                    "coulomb_failure_stress_change_mpa",
                    (shear + friction * tensile).into(),
                ),
            ])
        } else {
            Value::Null
        };
        output.push(Value::object([
            ("id", label(row, "id")?.into()),
            ("displacement_enu_m", vector(displacement)),
            (
                "displacement_gradient_enu",
                Value::Array(jacobian.into_iter().map(vector).collect()),
            ),
            (
                "strain_enu",
                Value::Array(strain.into_iter().map(vector).collect()),
            ),
            (
                "stress_change_tension_positive_enu_mpa",
                Value::Array(stress.into_iter().map(vector).collect()),
            ),
            ("receiver", receiver),
        ]));
    }
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("stations", Value::Array(output)),
            (
                "citation",
                "https://www.bosai.go.jp/information/pdf/Okada_1992_BSSA.pdf".into(),
            ),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_strike_slip_matches_the_published_surface_checklist() {
        // Okada (1985), Table 2, Case 2 strike slip. Translate the published
        // lower-corner origin to the top midpoint and use their λ = μ.
        let dip = 70_f64.to_radians();
        let request = crate::json::parse(&format!(
            r#"{{"source":"Okada 1985 Table 2 Case 2", "poisson_ratio":0.25,
                "shear_modulus_gpa":30,
                "fault":{{"strike_deg":90,"dip_deg":70,"top_depth_m":{},
                "length_m":3,"width_m":2,"strike_slip_m":1,"reverse_slip_m":0,"opening_m":0}},
                "stations":[{{"id":"surface","east_m":0.5,"north_m":{},"up_m":0}}]}}"#,
            4.0 - 2.0 * dip.sin(),
            3.0 - 2.0 * dip.cos(),
        ))
        .unwrap();
        let report = run(&request).unwrap();
        let result = field(&report, "result").unwrap();
        let station = &list(field(result, "stations").unwrap(), "stations", 1, 1).unwrap()[0];
        let vector = list(
            field(station, "displacement_enu_m").unwrap(),
            "vector",
            3,
            3,
        )
        .unwrap();
        let tensor = list(
            field(station, "displacement_gradient_enu").unwrap(),
            "tensor",
            3,
            3,
        )
        .unwrap();
        let expected = [
            [-8.689e-3, -1.220e-3, 2.470e-4],
            [-4.298e-3, -8.191e-3, -5.814e-4],
            [-2.747e-3, -5.175e-3, 2.945e-4],
        ];
        for ((&reference, displacement), gradient) in expected.iter().zip(vector).zip(tensor) {
            let gradient = list(gradient, "gradient row", 3, 3).unwrap();
            let calculated = [displacement, &gradient[0], &gradient[1]];
            for (value, expected) in calculated.into_iter().zip(reference) {
                assert!((value.number().unwrap() - expected).abs() < 1e-6);
            }
        }
    }
}
