//! Local terrain derivatives, priority-flood drainage and elastic flexure.

use crate::{
    data::Body,
    experiment::{Reference, field, fields, label, list},
    json::Value,
    numerics::{exp, ln, sin_cos},
    packs::{Pack, profile},
    research::{bounded, count, receipt},
};
use std::{cmp::Ordering, collections::BinaryHeap};

pub(crate) const TERRAIN: &str = "palikoi-terrain-drainage/1";
pub(crate) const FLEXURE: &str = "palikoi-flexural-profile/1";

#[derive(Clone, Copy)]
struct Entry(f64, usize);

impl Eq for Entry {}
impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .0
            .total_cmp(&self.0)
            .then_with(|| other.1.cmp(&self.1))
    }
}

struct Raster {
    width: usize,
    height: usize,
    dx: f64,
    dy: f64,
    height_m: Vec<Option<f64>>,
}

const OFFSETS: [(isize, isize); 8] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, -1),
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
];

impl Raster {
    fn neighbor(&self, i: usize, (r, c): (isize, isize)) -> Option<usize> {
        let row = (i / self.width).checked_add_signed(r)?;
        let column = (i % self.width).checked_add_signed(c)?;
        (row < self.height && column < self.width).then_some(row * self.width + column)
    }

    fn distance(&self, a: usize, b: usize) -> f64 {
        (if a % self.width != b % self.width {
            self.dx * self.dx
        } else {
            0.0
        } + if a / self.width != b / self.width {
            self.dy * self.dy
        } else {
            0.0
        })
        .sqrt()
    }

    fn flood(&self) -> (Vec<Option<f64>>, Vec<Option<usize>>, Vec<usize>) {
        let mut heap = BinaryHeap::new();
        let mut filled = vec![None; self.height_m.len()];
        let mut parents = vec![None; self.height_m.len()];
        let mut order = Vec::new();
        for (i, z) in self.height_m.iter().enumerate() {
            if let Some(z) = z
                && OFFSETS.iter().any(|&offset| {
                    self.neighbor(i, offset)
                        .is_none_or(|j| self.height_m[j].is_none())
                })
            {
                filled[i] = Some(*z);
                heap.push(Entry(*z, i));
            }
        }
        while let Some(Entry(z, i)) = heap.pop() {
            order.push(i);
            for offset in OFFSETS {
                let Some(j) = self.neighbor(i, offset) else {
                    continue;
                };
                if let Some(value) = self.height_m[j]
                    && filled[j].is_none()
                {
                    let next = value.max(z);
                    filled[j] = Some(next);
                    parents[j] = Some(i);
                    heap.push(Entry(next, j));
                }
            }
        }
        let mut rank = vec![usize::MAX; filled.len()];
        for (j, &i) in order.iter().enumerate() {
            rank[i] = j;
        }
        for &i in &order {
            if parents[i].is_none() {
                continue;
            }
            let Some(z) = filled[i] else { continue };
            parents[i] = OFFSETS
                .iter()
                .filter_map(|&offset| {
                    let j = self.neighbor(i, offset)?;
                    let descent = (z - filled[j]?) / self.distance(i, j);
                    (rank[j] < rank[i] && descent > 0.0).then_some((j, descent))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(j, _)| j)
                .or(parents[i]);
        }
        (filled, parents, order)
    }

    fn shape(&self, i: usize) -> Option<[Value; 5]> {
        let samples: Vec<_> = OFFSETS
            .iter()
            .map(|&offset| self.height_m[self.neighbor(i, offset)?])
            .collect::<Option<_>>()?;
        let samples: [f64; 8] = samples.try_into().ok()?;
        let [nw, n, ne, w, e, sw, s, se] = samples;
        let z = self.height_m[i]?;
        let gx = (ne + 2.0 * e + se - nw - 2.0 * w - sw) / (8.0 * self.dx);
        let gy = (nw + 2.0 * n + ne - sw - 2.0 * s - se) / (8.0 * self.dy);
        let xx = (e - 2.0 * z + w) / self.dx.powi(2);
        let yy = (n - 2.0 * z + s) / self.dy.powi(2);
        let xy = (ne - nw - se + sw) / (4.0 * self.dx * self.dy);
        let slope2 = gx * gx + gy * gy;
        let range = samples
            .into_iter()
            .chain([z])
            .fold((z, z), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Some([
            slope2.sqrt().atan().to_degrees().into(),
            if slope2 > 1e-20 {
                (-gx).atan2(-gy).to_degrees().rem_euclid(360.0).into()
            } else {
                Value::Null
            },
            if slope2 > 1e-20 {
                ((xx * gy * gy - 2.0 * xy * gx * gy + yy * gx * gx) / (slope2 * slope2.sqrt()))
                    .into()
            } else {
                Value::Null
            },
            if slope2 > 1e-20 {
                ((xx * gx * gx + 2.0 * xy * gx * gy + yy * gy * gy)
                    / (slope2 * (1.0 + slope2).powf(1.5)))
                .into()
            } else {
                Value::Null
            },
            (range.1 - range.0).into(),
        ])
    }
}

pub(crate) fn needs_grid_pack(request: &Value) -> bool {
    request.get("grid").is_some()
}

pub(crate) fn terrain_from_request(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let Some(selection) = request.get("grid") else {
        return terrain(request);
    };
    fields(
        request,
        "native elevation analysis",
        &[
            "source",
            "grid",
            "channel_area_m2",
            "reference_area_m2",
            "concavity",
        ],
    )?;
    fields(
        selection,
        "native elevation selection",
        &[
            "body",
            "pack",
            "version",
            "layer",
            "manifest_sha256",
            "layer_sha256",
            "first_column",
            "first_row",
            "width",
            "height",
        ],
    )?;
    let body = match label(selection, "body")? {
        "Earth" => Body::Earth,
        "Moon" => Body::Moon,
        "Mars" => Body::Mars,
        _ => return Err("Choose Earth, Moon or Mars for the elevation grid.".into()),
    };
    let source = Reference::resolve(selection, installed, body)?;
    if source.pack.manifest_sha256() != label(selection, "manifest_sha256")?
        || source.layer.digest()? != label(selection, "layer_sha256")?
    {
        return Err("The installed grid differs from the requested pack or layer SHA-256.".into());
    }
    let grid = profile::elevation_grid(source.pack, source.layer)?
        .ok_or("Choose a native elevation grid in metres.")?;
    let x = count(selection, "first_column", 0, grid.width.saturating_sub(3))?;
    let y = count(selection, "first_row", 0, grid.height.saturating_sub(3))?;
    let width = count(selection, "width", 3, (grid.width - x).min(2048))?;
    let height = count(selection, "height", 3, (grid.height - y).min(2048))?;
    if width * height > 250_000 {
        return Err("Select a native elevation window of at most 250,000 cells.".into());
    }
    let bounds = grid.geographic_bounds();
    let lon_step = (bounds.east - bounds.west) / grid.width as f64;
    let lat_step = (bounds.north - bounds.south) / grid.height as f64;
    let midpoint = bounds.north - (y as f64 + height as f64 * 0.5) * lat_step;
    let cosine = sin_cos(midpoint.to_radians()).1;
    let min_cosine = [y, y + height]
        .into_iter()
        .map(|row| sin_cos((bounds.north - row as f64 * lat_step).to_radians()).1)
        .fold(1.0, f64::min);
    if min_cosine <= 0.0 || (cosine - min_cosine) / cosine > 0.01 {
        return Err("Use a smaller latitude range for constant east–west spacing.".into());
    }
    let radius = profile::radius(body).expect("supported body");
    let dx = radius * lon_step.to_radians() * cosine;
    let dy = radius * lat_step.to_radians();
    let values = (y..y + height)
        .flat_map(|row| {
            (x..x + width).map(move |column| {
                grid.native_cell(column, row)
                    .and_then(|cell| cell.value)
                    .map_or(Value::Null, Value::from)
            })
        })
        .collect();
    let expanded = Value::object([
        ("source", field(request, "source")?.clone()),
        ("width", (width as f64).into()),
        ("height", (height as f64).into()),
        ("dx_m", dx.into()),
        ("dy_m", dy.into()),
        ("elevation_m", Value::Array(values)),
        (
            "channel_area_m2",
            field(request, "channel_area_m2")?.clone(),
        ),
        (
            "reference_area_m2",
            field(request, "reference_area_m2")?.clone(),
        ),
        ("concavity", field(request, "concavity")?.clone()),
    ]);
    let analysis = terrain(&expanded)?;
    let Value::Object(mut result) = field(&analysis, "result")?.clone() else {
        return Err("Missing terrain analysis result.".into());
    };
    result.insert("grid_provenance".into(), source.provenance()?);
    result.insert("spacing_m".into(), Value::Array(vec![dx.into(), dy.into()]));
    result.insert("midpoint_latitude_deg".into(), midpoint.into());
    Ok(receipt(TERRAIN, request, Value::Object(result)))
}

pub(crate) fn terrain(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "terrain analysis",
        &[
            "source",
            "width",
            "height",
            "dx_m",
            "dy_m",
            "elevation_m",
            "channel_area_m2",
            "reference_area_m2",
            "concavity",
        ],
    )?;
    label(request, "source")?;
    let width = count(request, "width", 3, 2048)?;
    let height = count(request, "height", 3, 2048)?;
    if width * height > 250_000 {
        return Err("Select a terrain window of at most 250,000 cells.".into());
    }
    let height_m = list(
        field(request, "elevation_m")?,
        "row-major elevation cells",
        width * height,
        width * height,
    )?
    .iter()
    .map(|z| match z {
        Value::Null => Ok(None),
        _ => z
            .number()
            .filter(|v| (-15_000.0..=30_000.0).contains(v))
            .map(Some)
            .ok_or("Use elevations in metres or null cells."),
    })
    .collect::<Result<Vec<_>, _>>()?;
    let raster = Raster {
        width,
        height,
        height_m,
        dx: bounded(request, "dx_m", 0.01, 50_000.0)?,
        dy: bounded(request, "dy_m", 0.01, 50_000.0)?,
    };
    let critical = bounded(request, "channel_area_m2", 0.0001, 1e16)?;
    let reference = bounded(request, "reference_area_m2", 0.0001, 1e16)?;
    let theta = bounded(request, "concavity", 0.0, 1.5)?;
    let (filled, receiver, order) = raster.flood();
    let mut area = vec![raster.dx * raster.dy; filled.len()];
    for &i in order.iter().rev() {
        if let Some(j) = receiver[i] {
            area[j] += area[i];
        }
    }
    let mut chi = vec![0.0; filled.len()];
    let factor = |area| exp(theta * ln(reference / area));
    for &i in &order {
        if let Some(j) = receiver[i] {
            chi[i] = chi[j] + raster.distance(i, j) * 0.5 * (factor(area[i]) + factor(area[j]));
        }
    }
    let mut sorted: Vec<_> = raster.height_m.iter().flatten().copied().collect();
    sorted.sort_by(f64::total_cmp);
    let low = *sorted.first().ok_or("No valid terrain samples.")?;
    let high = *sorted.last().ok_or("No valid terrain samples.")?;
    let integral = if high > low {
        (sorted.iter().map(|z| (z - low) / (high - low)).sum::<f64>() / sorted.len() as f64).into()
    } else {
        Value::Null
    };
    let rows = filled
        .iter()
        .enumerate()
        .map(|(i, value)| {
            value.map_or(Value::Null, |z| {
                let [slope, aspect, plan, profile, relief] = raster
                    .shape(i)
                    .unwrap_or_else(|| std::array::from_fn(|_| Value::Null));
                let channel = area[i] >= critical;
                let ksn = receiver[i].filter(|_| channel).and_then(|j| {
                    filled[j].map(|tail| {
                        (z - tail).max(0.0) / raster.distance(i, j) * exp(theta * ln(area[i]))
                    })
                });
                Value::object([
                    ("filled_elevation_m", z.into()),
                    ("area_m2", area[i].into()),
                    (
                        "d8_receiver_zero_based",
                        receiver[i].map_or(Value::Null, |j| (j as f64).into()),
                    ),
                    ("horn_slope_deg", slope),
                    ("downslope_aspect_deg", aspect),
                    ("plan_curvature_inverse_m", plan),
                    ("profile_curvature_inverse_m", profile),
                    ("local_relief_m", relief),
                    ("channel", Value::Bool(channel)),
                    ("chi_m", if channel { chi[i].into() } else { Value::Null }),
                    ("normalized_steepness", ksn.map_or(Value::Null, Value::from)),
                ])
            })
        })
        .collect();
    Ok(receipt(TERRAIN,request,Value::object([
        ("cells",Value::Array(rows)),("hypsometric_integral",integral),
        ("elevation_percentiles_m",Value::Array((0..=20).map(|i|
            crate::uq::quantile(&sorted,f64::from(i)*0.05).into()).collect())),
        ("scope","North-up rectangular cells at constant stated metre spacing. Edges and missing-cell boundaries are outlets. Curvature and slope require a complete 3×3 neighborhood.".into()),
    ])))
}

pub(crate) fn flexure(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "flexural profile",
        &[
            "source",
            "spacing_m",
            "load_pa",
            "elastic_thickness_m",
            "young_modulus_pa",
            "poisson_ratio",
            "density_contrast_kg_m3",
        ],
    )?;
    label(request, "source")?;
    let dx = bounded(request, "spacing_m", 1.0, 1e6)?;
    let young = bounded(request, "young_modulus_pa", 1e8, 5e11)?;
    let te = bounded(request, "elastic_thickness_m", 0.0, 500_000.0)?;
    let nu = bounded(request, "poisson_ratio", 0.0, 0.49)?;
    let restoring = 9.80665 * bounded(request, "density_contrast_kg_m3", 10.0, 5000.0)?;
    let rigidity = young * te.powi(3) / (12.0 * (1.0 - nu * nu));
    let values: Vec<_> = list(field(request, "load_pa")?, "load profile", 4, 2048)?
        .iter()
        .map(|v| {
            v.number()
                .filter(|x| x.abs() <= 1e12)
                .ok_or("Use signed pressure loads in Pa.")
        })
        .collect::<Result<_, _>>()?;
    let n = values.len();
    let scale = std::f64::consts::TAU / n as f64;
    let mut deflection = vec![0.0; n];
    for i in 0..=n / 2 {
        let k = i as f64 * scale / dx;
        let (a, b) = values
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(a, b), (j, &load)| {
                let (s, c) = sin_cos(i as f64 * j as f64 * scale);
                (a + load * c, b + load * s)
            });
        let weight = if i == 0 || 2 * i == n { 1.0 } else { 2.0 };
        let divisor = (restoring + rigidity * k.powi(4)) * n as f64;
        for (j, w) in deflection.iter_mut().enumerate() {
            let (s, c) = sin_cos(i as f64 * j as f64 * scale);
            *w += weight * (a * c + b * s) / divisor;
        }
    }
    Ok(receipt(
        FLEXURE,
        request,
        Value::object([
            (
                "deflection_down_positive_m",
                Value::Array(deflection.into_iter().map(Value::from).collect()),
            ),
            ("flexural_rigidity_nm", rigidity.into()),
            (
                "boundary",
                "Periodic profile with hydrostatic restoring force.".into(),
            ),
        ]),
    ))
}
