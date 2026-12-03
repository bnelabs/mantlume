//! Ordinary kriging for hard partitions and mapped fault networks, plus 3D geostatistics.

pub(crate) mod krige3d;
mod routing;

use crate::{
    compositional::dot,
    data::Body,
    experiment::{Coordinate, Reference, field, fields, label, list, locate},
    json::Value,
    numerics::exp,
    packs::{Dataset, Kind, Pack},
    research::{bounded, receipt},
};
use routing::Routing;
use std::collections::BTreeMap;

pub(crate) const FORMAT: &str = "spatial-barrier-gp/v1";
type XY = (f64, f64);

#[derive(Clone, Copy)]
enum Kernel {
    Spherical,
    Exponential,
    Matern,
}

impl Kernel {
    fn correlation(self, r: f64) -> f64 {
        match self {
            Self::Spherical if r >= 1.0 => 0.0,
            Self::Spherical => 1.0 - 1.5 * r + 0.5 * r.powi(3),
            Self::Exponential => exp(-r),
            Self::Matern => {
                let x = 3.0_f64.sqrt() * r;
                (1.0 + x) * exp(-x)
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Spherical => "spherical",
            Self::Exponential => "exponential",
            Self::Matern => "matern-3/2",
        }
    }
}

#[derive(Clone, Copy)]
struct Variogram {
    kernel: Kernel,
    range: f64,
    sill: f64,
    nugget: f64,
}

impl Variogram {
    fn covariance(self, distance: f64) -> f64 {
        self.sill * self.kernel.correlation(distance / self.range)
    }

    fn value(self) -> Value {
        Value::object([
            ("model", self.kernel.name().into()),
            ("range_m", self.range.into()),
            ("partial_sill", self.sill.into()),
            ("nugget", self.nugget.into()),
        ])
    }
}

#[derive(Clone, Copy)]
struct Metric {
    azimuth: f64,
    ratio: f64,
}

impl Metric {
    fn distance(self, a: XY, b: XY) -> f64 {
        let (s, c) = self.azimuth.sin_cos();
        let (x, y) = (a.0 - b.0, a.1 - b.1);
        (x * s + y * c).hypot((x * c - y * s) * self.ratio)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Region<'a> {
    label: Option<&'a str>,
    polygon: Option<u64>,
    sides: Vec<bool>,
    component: Option<usize>,
}

struct Node<'a> {
    id: &'a str,
    position: XY,
    region: Region<'a>,
    features: Vec<f64>,
}

impl Node<'_> {
    fn covariance(&self, other: &Self, model: Variogram, metric: Metric) -> f64 {
        if self.features.is_empty() {
            model.covariance(metric.distance(self.position, other.position))
        } else {
            model.sill * dot(&self.features, &other.features)
        }
    }
}

struct Observation<'a> {
    node: Node<'a>,
    value: f64,
    sigma_sq: f64,
}

struct Barrier {
    a: XY,
    b: XY,
}

impl Barrier {
    fn side(&self, position: XY) -> Result<bool, String> {
        let dx = self.b.0 - self.a.0;
        let dy = self.b.1 - self.a.1;
        let signed = dx * (position.1 - self.a.1) - dy * (position.0 - self.a.0);
        if signed.abs() <= 1e-7 * dx.hypot(dy) {
            return Err("A station lies on a hard fault boundary. Move it within a known terrane or use a polygon partition.".into());
        }
        Ok(signed > 0.0)
    }
}

struct Frame {
    origin: Option<Coordinate>,
    barriers: Vec<Barrier>,
}

impl Frame {
    fn local(origin: Coordinate, geo: Coordinate) -> XY {
        let dl = (geo.lon - origin.lon + 180.0).rem_euclid(360.0) - 180.0;
        let radius = Body::Earth.map_radius_m();
        (
            dl.to_radians() * origin.lat.to_radians().cos() * radius,
            (geo.lat - origin.lat).to_radians() * radius,
        )
    }

    fn projected(&self, geo: Coordinate) -> Result<XY, String> {
        let origin = self
            .origin
            .ok_or("Set an origin for geographic coordinates.")?;
        let projected = Self::local(origin, geo);
        if projected.0.hypot(projected.1) > 750_000.0 || origin.lat.abs() > 85.0 {
            return Err("Use a regional tangent plane within 750 km of the geographic origin and away from the poles.".into());
        }
        Ok(projected)
    }

    fn position(&self, row: &Value) -> Result<(XY, Option<Coordinate>), String> {
        if self.origin.is_some() {
            let geo = Coordinate {
                lat: bounded(row, "latitude", -90.0, 90.0)?,
                lon: bounded(row, "longitude", -180.0, 180.0)?,
            };
            Ok((self.projected(geo)?, Some(geo)))
        } else {
            Ok((
                (
                    bounded(row, "x_m", -1e7, 1e7)?,
                    bounded(row, "y_m", -1e7, 1e7)?,
                ),
                None,
            ))
        }
    }

    fn node<'a>(
        &self,
        row: &'a Value,
        terrane: Option<&Reference<'_>>,
    ) -> Result<Node<'a>, String> {
        let (position, geo) = self.position(row)?;
        let polygon = if let Some(terrane) = terrane {
            let geo =
                geo.ok_or("A mapped terrane layer requires geographic station coordinates.")?;
            let Dataset::Vector(vector) = terrane.layer.dataset()? else {
                return Err("Select a polygon layer for mapped terranes.".into());
            };
            let contains: Vec<_> = vector.containing(geo.lat, geo.lon).take(2).collect();
            let [feature] = contains.as_slice() else {
                return Err(format!(
                    "Station {} must be in exactly one mapped terrane.",
                    label(row, "id")?
                ));
            };
            Some(u64::from(feature.id))
        } else {
            None
        };
        let sides = self
            .barriers
            .iter()
            .map(|barrier| barrier.side(position))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Node {
            id: label(row, "id")?,
            position,
            region: Region {
                label: row.get("terrane").and_then(Value::text),
                polygon,
                sides,
                component: None,
            },
            features: Vec::new(),
        })
    }
}

struct Bin {
    count: usize,
    distance: f64,
    gamma: f64,
}

fn experimental(
    observations: &[Observation<'_>],
    metric: Metric,
    direction: Option<f64>,
    routing: Option<&Routing>,
) -> Vec<Bin> {
    let mut pairs = Vec::new();
    for (i, first) in observations.iter().enumerate() {
        for second in &observations[..i] {
            if first.node.region != second.node.region {
                continue;
            }
            let a = first.node.position;
            let b = second.node.position;
            if routing.is_some_and(|graph| !graph.visible(a, b)) {
                continue;
            }
            if let Some(orientation) = direction {
                let bearing = (a.0 - b.0).atan2(a.1 - b.1);
                let delta = (bearing - orientation)
                    .abs()
                    .rem_euclid(std::f64::consts::PI);
                if delta.min(std::f64::consts::PI - delta) > 22.5_f64.to_radians() {
                    continue;
                }
            }
            let distance = metric.distance(a, b);
            if distance > 0.0 {
                pairs.push((distance, 0.5 * (first.value - second.value).powi(2)));
            }
        }
    }
    let maximum = pairs.iter().map(|pair| pair.0).fold(0.0, f64::max);
    let mut bins: Vec<_> = (0..12)
        .map(|_| Bin {
            count: 0,
            distance: 0.0,
            gamma: 0.0,
        })
        .collect();
    for (distance, gamma) in pairs {
        let index = ((distance * 12.0 / maximum) as usize).min(11);
        bins[index].count += 1;
        bins[index].gamma += gamma;
        bins[index].distance += distance;
    }
    bins.into_iter()
        .filter(|bin| bin.count > 0)
        .map(|bin| Bin {
            count: bin.count,
            distance: bin.distance / bin.count as f64,
            gamma: bin.gamma / bin.count as f64,
        })
        .collect()
}

fn fit(bins: &[Bin]) -> Result<Variogram, String> {
    let largest = bins.iter().map(|bin| bin.gamma).fold(0.0, f64::max);
    if bins.len() < 3 || largest <= 0.0 {
        return Err(
            "Supply a fixed variogram for limited or constant within-terrane observations.".into(),
        );
    }
    let mut best: Option<(f64, Variogram)> = None;
    let span = bins.last().ok_or("No populated variogram bins.")?.distance;
    for kernel in [Kernel::Spherical, Kernel::Exponential, Kernel::Matern] {
        for step in 0..26 {
            let range = span * 2.0_f64.powf(f64::from(step) * 0.2 - 3.0);
            let weight = |bin: &Bin| bin.count as f64 / bin.gamma.max(largest * 0.04).powi(2);
            let x = |bin: &Bin| 1.0 - kernel.correlation(bin.distance / range);
            let mass = bins.iter().map(weight).sum::<f64>();
            let mx = bins.iter().map(|bin| weight(bin) * x(bin)).sum::<f64>() / mass;
            let my = bins.iter().map(|bin| weight(bin) * bin.gamma).sum::<f64>() / mass;
            let variance = bins
                .iter()
                .map(|bin| weight(bin) * (x(bin) - mx).powi(2))
                .sum::<f64>();
            if variance <= 1e-18 {
                continue;
            }
            let slope = bins
                .iter()
                .map(|bin| weight(bin) * (x(bin) - mx) * (bin.gamma - my))
                .sum::<f64>()
                / variance;
            let nugget = (my - slope * mx).max(0.0);
            let sill = if nugget == 0.0 {
                let denominator = bins
                    .iter()
                    .map(|bin| weight(bin) * x(bin).powi(2))
                    .sum::<f64>();
                bins.iter()
                    .map(|bin| weight(bin) * x(bin) * bin.gamma)
                    .sum::<f64>()
                    / denominator
            } else {
                slope
            };
            if !sill.is_finite() || sill <= 0.0 {
                continue;
            }
            let error = bins
                .iter()
                .map(|bin| weight(bin) * (bin.gamma - nugget - sill * x(bin)).powi(2))
                .sum::<f64>();
            if best.as_ref().is_none_or(|(prior, _)| error < *prior) {
                best = Some((
                    error,
                    Variogram {
                        kernel,
                        range,
                        sill,
                        nugget,
                    },
                ));
            }
        }
    }
    best.map(|(_, variogram)| variogram).ok_or_else(|| {
        "Could not fit a positive variogram. Supply calibrated covariance parameters.".into()
    })
}

struct Block<'a> {
    observations: Vec<&'a Observation<'a>>,
    factor: Vec<Vec<f64>>,
    weights: Vec<f64>,
    alpha: Vec<f64>,
    center: f64,
    mass: f64,
}

fn triangular_solve(factor: &[Vec<f64>], right: &[f64]) -> Vec<f64> {
    let n = right.len();
    let mut solution = right.to_vec();
    for i in 0..n {
        solution[i] = (solution[i] - dot(&factor[i][..i], &solution[..i])) / factor[i][i];
    }
    for i in (0..n).rev() {
        let value: f64 = factor[i + 1..]
            .iter()
            .zip(&solution[i + 1..])
            .map(|(row, x)| row[i] * x)
            .sum();
        solution[i] = (solution[i] - value) / factor[i][i];
    }
    solution
}

impl<'a> Block<'a> {
    fn fit(
        observations: Vec<&'a Observation<'a>>,
        model: Variogram,
        metric: Metric,
    ) -> Result<Self, String> {
        let n = observations.len();
        let mut factor = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let a = observations[i];
                let b = observations[j];
                let mut value = a.node.covariance(&b.node, model, metric)
                    - dot(&factor[i][..j], &factor[j][..j]);
                if i == j {
                    value += model.nugget + a.sigma_sq;
                    if value <= model.sill * 1e-14 || !value.is_finite() {
                        return Err("Kriging covariance is singular. Review duplicate positions and the measurement nugget.".into());
                    }
                    factor[i][j] = value.sqrt();
                } else {
                    factor[i][j] = value / factor[j][j];
                }
            }
        }
        let weights = triangular_solve(&factor, &vec![1.0; n]);
        let mass = weights.iter().sum::<f64>();
        let measured: Vec<_> = observations.iter().map(|row| row.value).collect();
        let center = dot(&weights, &measured) / mass;
        let residual: Vec<_> = measured.into_iter().map(|value| value - center).collect();
        let alpha = triangular_solve(&factor, &residual);
        Ok(Self {
            observations,
            factor,
            weights,
            alpha,
            center,
            mass,
        })
    }

    fn cross_validation(&self) -> Vec<Value> {
        let n = self.observations.len();
        if n < 2 {
            return Vec::new();
        }
        self.observations
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let mut basis = vec![0.0; n];
                basis[index] = 1.0;
                let diagonal = triangular_solve(&self.factor, &basis)[index]
                    - self.weights[index].powi(2) / self.mass;
                if diagonal <= 0.0 {
                    return None;
                }
                let residual = self.alpha[index] / diagonal;
                let sigma = (1.0 / diagonal).sqrt();
                Some(Value::object([
                    ("id", row.node.id.into()),
                    ("observed", row.value.into()),
                    ("predicted", (row.value - residual).into()),
                    ("residual", residual.into()),
                    ("predictive_sigma", sigma.into()),
                    (
                        "covered_95",
                        Value::Bool(residual.abs() <= 1.959_964 * sigma),
                    ),
                ]))
            })
            .collect()
    }

    fn predict(&self, node: &Node<'_>, model: Variogram, metric: Metric) -> (f64, f64) {
        let cross: Vec<_> = self
            .observations
            .iter()
            .map(|row| row.node.covariance(node, model, metric))
            .collect();
        let prediction = self.center + dot(&cross, &self.alpha);
        let variance = model.sill - dot(&cross, &triangular_solve(&self.factor, &cross))
            + (1.0 - dot(&self.weights, &cross)).powi(2) / self.mass;
        (prediction, variance.max(0.0))
    }
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    request.get("terrane_layer").is_some() || request.get("fault_layers").is_some()
}

pub(crate) fn run(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "spatial interpolation",
        &[
            "source",
            "unit",
            "origin",
            "observations",
            "queries",
            "barriers",
            "terrane_layer",
            "fault_layers",
            "routing_grid",
            "anisotropy",
            "variogram",
            "variogram_direction_deg",
        ],
    )?;
    label(request, "source")?;
    let unit = label(request, "unit")?;
    let mut frame = Frame {
        origin: request.get("origin").map(locate).transpose()?,
        barriers: Vec::new(),
    };
    if let Some(barriers) = request.get("barriers") {
        for barrier in list(barriers, "hard boundaries", 0, 32)? {
            fields(barrier, "hard fault boundary", &["start", "end", "source"])?;
            label(barrier, "source")?;
            let a = frame.position(field(barrier, "start")?)?.0;
            let b = frame.position(field(barrier, "end")?)?.0;
            if (a.0 - b.0).hypot(a.1 - b.1) < 0.01 {
                return Err("Give distinct hard fault coordinates.".into());
            }
            frame.barriers.push(Barrier { a, b });
        }
    }
    let terrane = request
        .get("terrane_layer")
        .map(|entry| -> Result<Reference<'_>, String> {
            fields(
                entry,
                "pinned terrane",
                &[
                    "pack",
                    "version",
                    "layer",
                    "manifest_sha256",
                    "layer_sha256",
                ],
            )?;
            let layer = Reference::resolve(entry, packs, Body::Earth)?;
            if layer.layer.kind != Kind::Areas
                || layer.pack.manifest_sha256() != label(entry, "manifest_sha256")?
                || layer.layer.digest()? != label(entry, "layer_sha256")?
            {
                return Err("The terrane layer or manifest differs from its pin.".into());
            }
            Ok(layer)
        })
        .transpose()?;
    let mut observations = list(field(request, "observations")?, "observations", 2, 512)?
        .iter()
        .map(|row| {
            fields(
                row,
                "observation",
                &[
                    "id",
                    "x_m",
                    "y_m",
                    "latitude",
                    "longitude",
                    "terrane",
                    "value",
                    "sigma",
                ],
            )?;
            let sigma = row
                .get("sigma")
                .map_or(Ok(0.0), |_| bounded(row, "sigma", 0.0, 1e12))?;
            Ok(Observation {
                node: frame.node(row, terrane.as_ref())?,
                value: bounded(row, "value", -1e12, 1e12)?,
                sigma_sq: sigma.powi(2),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let metric = request.get("anisotropy").map_or(
        Ok(Metric {
            azimuth: 0.0,
            ratio: 1.0,
        }),
        |value| {
            fields(
                value,
                "anisotropic variogram",
                &["azimuth_deg", "major_to_minor"],
            )?;
            Ok::<_, String>(Metric {
                azimuth: bounded(value, "azimuth_deg", 0.0, 360.0)?.to_radians(),
                ratio: bounded(value, "major_to_minor", 1.0, 20.0)?,
            })
        },
    )?;
    let direction = request
        .get("variogram_direction_deg")
        .map(|_| bounded(request, "variogram_direction_deg", 0.0, 360.0).map(f64::to_radians))
        .transpose()?;
    let routing = Routing::setup(request, &frame, metric, packs)?;
    if let Some(graph) = &routing {
        if terrane.is_some() || !frame.barriers.is_empty() {
            return Err(
                "Choose either routed fault lines or hard polygon and straight-line partitions."
                    .into(),
            );
        }
        for row in &mut observations {
            row.node.region.component = Some(graph.region(row.node.position)?);
        }
    }
    let bins = experimental(&observations, metric, direction, routing.as_ref());
    let variogram = if let Some(input) = request.get("variogram") {
        fields(
            input,
            "fixed variogram",
            &["model", "range_m", "partial_sill", "nugget"],
        )?;
        let kernel = match label(input, "model")? {
            "spherical" => Kernel::Spherical,
            "exponential" => Kernel::Exponential,
            "matern-3/2" => Kernel::Matern,
            _ => return Err("Choose spherical, exponential or matern-3/2 covariance.".into()),
        };
        Variogram {
            kernel,
            range: bounded(input, "range_m", 0.01, 1e9)?,
            sill: bounded(input, "partial_sill", 1e-20, 1e24)?,
            nugget: bounded(input, "nugget", 0.0, 1e24)?,
        }
    } else {
        fit(&bins)?
    };
    if let Some(graph) = &routing {
        for row in &mut observations {
            row.node.features = graph.features(row.node.position, variogram)?;
        }
    }
    let mut clusters = BTreeMap::<&Region<'_>, Vec<&Observation<'_>>>::new();
    for observation in &observations {
        clusters
            .entry(&observation.node.region)
            .or_default()
            .push(observation);
    }
    let blocks = clusters
        .into_iter()
        .map(|(region, rows)| Ok((region, Block::fit(rows, variogram, metric)?)))
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let queries = list(field(request, "queries")?, "prediction stations", 1, 20_000)?;
    let largest = blocks
        .values()
        .map(|block| block.observations.len())
        .max()
        .unwrap_or(1);
    let basis = routing.as_ref().map_or(0, Routing::basis_size);
    if queries.len() * largest * (largest + basis) > 80_000_000 {
        return Err("Reduce the prediction grid or partition the spatial interpolation.".into());
    }
    let predictions = queries
        .iter()
        .map(|row| {
            fields(
                row,
                "prediction station",
                &["id", "x_m", "y_m", "latitude", "longitude", "terrane"],
            )?;
            let mut node = frame.node(row, terrane.as_ref())?;
            if let Some(graph) = &routing {
                node.region.component = Some(graph.region(node.position)?);
                if blocks.contains_key(&node.region) {
                    node.features = graph.features(node.position, variogram)?;
                }
            }
            let estimate = blocks
                .get(&node.region)
                .map(|block| block.predict(&node, variogram, metric));
            Ok(Value::object([
                ("id", node.id.into()),
                ("x_m", node.position.0.into()),
                ("y_m", node.position.1.into()),
                (
                    "status",
                    if estimate.is_some() {
                        "predicted".into()
                    } else {
                        "unobserved-region".into()
                    },
                ),
                (
                    "prediction",
                    estimate.map_or(Value::Null, |estimate| estimate.0.into()),
                ),
                (
                    "kriging_variance",
                    estimate.map_or(Value::Null, |estimate| estimate.1.into()),
                ),
                (
                    "kriging_sigma",
                    estimate.map_or(Value::Null, |estimate| estimate.1.sqrt().into()),
                ),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let validation: Vec<_> = blocks.values().flat_map(Block::cross_validation).collect();
    let n = validation.len() as f64;
    let residual_ss = validation
        .iter()
        .filter_map(|row| row.get("residual").and_then(Value::number))
        .map(|v| v.powi(2))
        .sum::<f64>();
    let observed: Vec<_> = validation
        .iter()
        .filter_map(|row| row.get("observed").and_then(Value::number))
        .collect();
    let mean = observed.iter().sum::<f64>() / n.max(1.0);
    let ss = observed.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
    let covered = validation
        .iter()
        .filter(|row| row.get("covered_95") == Some(&Value::Bool(true)))
        .count();
    let mut result = Value::object([
        ("unit", unit.into()),
        ("variogram", variogram.value()),
        ("regions", (blocks.len() as f64).into()),
        (
            "experimental_variogram",
            Value::Array(
                bins.into_iter()
                    .map(|bin| {
                        Value::object([
                            ("pairs", (bin.count as f64).into()),
                            ("lag_m", bin.distance.into()),
                            ("semivariance", bin.gamma.into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("predictions", Value::Array(predictions)),
        (
            "leave_one_out",
            Value::object([
                ("variogram_refit", Value::Bool(false)),
                ("tested", n.into()),
                ("total_observations", (observations.len() as f64).into()),
                (
                    "rmse",
                    if n > 0.0 {
                        (residual_ss / n).sqrt().into()
                    } else {
                        Value::Null
                    },
                ),
                (
                    "r_squared",
                    if ss > 0.0 {
                        (1.0 - residual_ss / ss).into()
                    } else {
                        Value::Null
                    },
                ),
                (
                    "coverage_95",
                    if n > 0.0 {
                        (covered as f64 / n).into()
                    } else {
                        Value::Null
                    },
                ),
                ("records", Value::Array(validation)),
            ]),
        ),
    ]);
    if let (Some(graph), Value::Object(fields)) = (routing, &mut result) {
        fields.insert("fault_routing".into(), graph.receipt());
    }
    Ok(receipt(FORMAT, request, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_boundary_preserves_a_two_terrane_step() {
        let request = crate::json::parse(r#"{
          "source":"Two-terrrane synthetic step","unit":"mW/m²",
          "barriers":[{"source":"Synthetic fault","start":{"x_m":0,"y_m":-1000},"end":{"x_m":0,"y_m":1000}}],
          "observations":[{"id":"a","x_m":-100,"y_m":0,"value":12},{"id":"b","x_m":-200,"y_m":0,"value":12},
             {"id":"c","x_m":100,"y_m":0,"value":80},{"id":"d","x_m":200,"y_m":0,"value":80}],
          "queries":[{"id":"west","x_m":-0.1,"y_m":0},{"id":"east","x_m":0.1,"y_m":0}],
          "variogram":{"model":"exponential","range_m":5000,"partial_sill":1,"nugget":0.01}
        }"#).unwrap();
        let report = run(&request, &[]).unwrap();
        let result = field(&report, "result").unwrap();
        let predictions = list(field(result, "predictions").unwrap(), "predictions", 2, 2).unwrap();
        for (prediction, expected) in predictions.iter().zip([12.0, 80.0]) {
            assert!(
                (prediction.get("prediction").unwrap().number().unwrap() - expected).abs() < 1e-12
            );
        }
        let validation = field(result, "leave_one_out").unwrap();
        assert_eq!(validation.get("tested").and_then(Value::number), Some(4.0));
        assert_eq!(
            validation.get("coverage_95").and_then(Value::number),
            Some(1.0)
        );
    }
}
