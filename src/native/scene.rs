use super::atlas_imagery::ImageryFrame;
use super::ffi::{Color, Painter, Point, Rect};
use crate::crystal::Crystal;
use crate::data::{self, Body};
use crate::geometry::{Camera, Vec3};
use crate::packs::Grid;
use crate::raster::Raster;

pub const SPACE: Color = Color::rgb(13, 20, 30);

const ROCK_COLORS: [[u8; 3]; 17] = [
    [0, 0, 0],
    [209, 185, 113],
    [176, 85, 105],
    [212, 144, 89],
    [121, 113, 164],
    [160, 148, 106],
    [136, 180, 161],
    [210, 130, 172],
    [135, 101, 161],
    [184, 125, 141],
    [199, 98, 102],
    [80, 137, 179],
    [193, 100, 80],
    [152, 128, 162],
    [209, 176, 181],
    [0, 0, 0],
    [217, 235, 241],
];

#[derive(Clone, Copy)]
pub struct Projection {
    pub center: Point,
    pub radius: f64,
    basis: [Vec3; 3],
}

impl Projection {
    pub fn new(camera: Camera, bounds: Rect) -> Self {
        Self {
            center: Point {
                x: bounds.x() + bounds.w() * 0.5,
                y: bounds.y() + bounds.h() * 0.49,
            },
            radius: bounds.w().min(bounds.h()) * 0.449 * camera.zoom,
            basis: camera.basis(),
        }
    }

    pub fn project(self, v: Vec3) -> Option<Point> {
        let (x, y, depth) = self.project_plane(v);
        (depth > 0.0).then_some(Point {
            x: self.center.x + self.radius * x,
            y: self.center.y + self.radius * y,
        })
    }

    pub fn project_plane(self, v: Vec3) -> (f64, f64, f64) {
        let [east, north, front] = self.basis;
        (v.dot(east), -v.dot(north), v.dot(front))
    }

    pub fn locate(self, point: Point) -> (f64, f64) {
        (
            (point.x - self.center.x) / self.radius,
            (point.y - self.center.y) / self.radius,
        )
    }
}

fn sample(image: &Raster, latitude: f64, longitude: f64) -> [f64; 4] {
    let x = (longitude + 180.0).rem_euclid(360.0) / 360.0 * image.width as f64 - 0.5;
    let y = ((90.0 - latitude) / 180.0 * image.height as f64 - 0.5)
        .clamp(0.0, (image.height - 1) as f64);
    let x0 = (x.floor() as isize).rem_euclid(image.width as isize) as usize;
    let x1 = (x0 + 1) % image.width;
    let y0 = y.floor() as usize;
    let y1 = (y0 + 1).min(image.height - 1);
    let dx = x - x.floor();
    let dy = y.fract();
    std::array::from_fn(|channel| {
        let read = |u, v| f64::from(image.rgba[(v * image.width + u) * 4 + channel]);
        let upper = read(x0, y0) * (1.0 - dx) + read(x1, y0) * dx;
        let lower = read(x0, y1) * (1.0 - dx) + read(x1, y1) * dx;
        upper * (1.0 - dy) + lower * dy
    })
}

pub struct GlobeLayers<'a> {
    pub base: Option<&'a Raster>,
    pub imagery: Option<&'a ImageryFrame>,
    pub geology: Option<&'a data::GeologicMap>,
    pub lithology: bool,
    pub ocean_color: bool,
    pub height: &'a [&'a Grid],
}

pub fn globe(
    bounds: Rect,
    map: Projection,
    body: Body,
    layers: GlobeLayers<'_>,
    dragging: bool,
) -> Raster {
    let (limit, density) = if dragging {
        (510.0, 1.0)
    } else if layers.imagery.is_some() {
        (1680.0, 2.0)
    } else {
        (960.0, 1.25)
    };
    let scale = (limit / bounds.w().max(bounds.h())).min(density);
    let mut raster = Raster::new(
        (bounds.w() * scale).ceil().max(1.0) as usize,
        (bounds.h() * scale).ceil().max(1.0) as usize,
        [SPACE.0, SPACE.1, SPACE.2, 255],
    );
    let [east, north, front] = map.basis;
    let scale_radius = (map.radius * scale).recip();
    let to_color = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let earth = body == Body::Earth;
    for (y, row) in raster.rgba.chunks_exact_mut(raster.width * 4).enumerate() {
        let py = (y as f64 + 0.5 + (bounds.y() - map.center.y) * scale) * scale_radius;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let px = (x as f64 + 0.5 + (bounds.x() - map.center.x) * scale) * scale_radius;
            let length = px * px + py * py;
            if length >= 1.0 {
                let upper = 1.0 - (py + 0.25).abs().min(1.0);
                let radial = (1.0 - length.sqrt() / 2.25).max(0.0) * upper;
                let limb = if earth && length < 1.12 {
                    let distance = (length.sqrt() - 1.0) * map.radius;
                    (-distance / 4.4).exp() * (0.55 - 0.19 * py)
                } else {
                    0.0
                };
                let star = if (x * 9973 + y * 7919 + x * y * 17) % 121103 == 130 {
                    18.0
                } else {
                    0.0
                };
                pixel[0] = to_color(13.0 + limb * 50.0 + radial * 4.0 + star);
                pixel[1] = to_color(20.0 + limb * 101.0 + radial * 7.0 + star);
                pixel[2] = to_color(30.0 + limb * 167.0 + radial * 12.0 + star);
                continue;
            }
            let depth = (1.0 - length).sqrt();
            let vector = east * px - north * py + front * depth;
            let (latitude, longitude) = vector.geo();
            let detailed = layers
                .imagery
                .and_then(|image| image.sample(latitude, vector.1, longitude));
            let mut rgb = detailed.unwrap_or_else(|| {
                layers.base.map_or([26., 37., 51., 255.], |image| {
                    sample(image, latitude, longitude)
                })
            });
            if detailed.is_none()
                && earth
                && layers.ocean_color
                && rgb[2] > rgb[0] * 1.23
                && rgb[0] < 80.
            {
                let weight = (1.0 - rgb[0] / 80.0).max(0.0);
                rgb[1] += 16.0 * weight;
                rgb[2] += 37.0 * weight;
            }
            if earth && layers.lithology {
                let index = data::lithology(latitude, longitude) as usize;
                if index != 0 && index != 15 {
                    for (channel, rock) in rgb.iter_mut().zip(ROCK_COLORS[index]) {
                        *channel = *channel * 0.52 + f64::from(rock) * 0.48;
                    }
                }
            }
            if let Some(unit) = layers.geology.and_then(|grid| grid.at(latitude, longitude)) {
                for (channel, tint) in rgb.iter_mut().zip(unit.color).take(3) {
                    *channel = *channel * 0.38 + f64::from(tint) * 0.62;
                }
            }
            if let Some((grid, height)) = layers.height.iter().rev().find_map(|grid| {
                grid.sample(latitude, longitude)
                    .map(|height| (grid, height))
            }) {
                let level = ((height - grid.display_low) / (grid.display_high - grid.display_low))
                    .clamp(0., 1.);
                let color = if level < 0.51 {
                    let x = level / 0.51;
                    [34. + x * 79., 63. + x * 89., 103. + x * 54.]
                } else {
                    let x = (level - 0.51) / 0.49;
                    [113. + x * 119., 152. + x * 60., 157. + x * 34.]
                };
                for (channel, tint) in rgb.iter_mut().zip(color) {
                    *channel = *channel * 0.25 + tint * 0.75;
                }
            }
            let incidence = (-0.32 * px - 0.43 * py + 0.844 * depth).max(0.0);
            let (light, offset) = if detailed.is_some() {
                (1.0, 0.0)
            } else {
                (0.49 + incidence * 0.56, 2.0)
            };
            let haze = if earth {
                (1.0 - depth).powi(4) * (0.12 + 0.18 * incidence)
            } else {
                0.0
            };
            for i in 0..3 {
                pixel[i] =
                    to_color((rgb[i] * light + offset) * (1. - haze) + [75., 147., 210.][i] * haze);
            }
        }
    }
    raster
}

pub fn crystal(
    p: &Painter,
    view: Rect,
    structure: &Crystal,
    yaw: f64,
    pitch: f64,
    zoom: f64,
    sketch: bool,
) {
    let center = structure.center();
    let scale = view.h().min(view.w()) * zoom
        / if structure.atoms.len() == 4 {
            5.5
        } else {
            24.5
        };
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    let projection = |position: Vec3| {
        let Vec3(x, y, z) = position - center;
        let depth = z * cos_yaw - x * sin_yaw;
        let height = y * cos_pitch - depth * sin_pitch;
        let depth = y * sin_pitch + depth * cos_pitch;
        let perspective = (34.0 - depth).max(16.0).recip() * 34.0;
        let point = Point {
            x: view.x() + view.w() * 0.5 + (x * cos_yaw + z * sin_yaw) * scale * perspective,
            y: view.y() + view.h() * 0.5 - height * scale * perspective,
        };
        (point, depth, perspective)
    };
    if structure.atoms.len() > 4 {
        let corners = (0..8)
            .map(|index| {
                let position = (0..3)
                    .filter(|n| index & (1 << n) != 0)
                    .fold(Vec3::default(), |v, n| v + structure.axes[n]);
                projection(position).0
            })
            .collect::<Vec<_>>();
        for index in 0..8 {
            for bit in [1, 2, 4] {
                if index & bit == 0 {
                    p.line(
                        corners[index],
                        corners[index | bit],
                        Color::rgb(72, 91, 111),
                        1.,
                    );
                }
            }
        }
    }
    let atoms = structure
        .atoms
        .iter()
        .map(|atom| projection(atom.position))
        .collect::<Vec<_>>();
    enum Primitive {
        Atom(usize),
        Bond(usize, usize),
    }
    let mut primitives = atoms
        .iter()
        .enumerate()
        .map(|(i, a)| (a.1, Primitive::Atom(i)))
        .collect::<Vec<_>>();
    primitives.extend(
        structure
            .bonds
            .iter()
            .map(|&(a, b)| ((atoms[a].1 + atoms[b].1) * 0.5, Primitive::Bond(a, b))),
    );
    primitives.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, primitive) in primitives {
        match primitive {
            Primitive::Bond(a, b) => {
                p.line(
                    atoms[a].0,
                    atoms[b].0,
                    Color::rgb(52, 62, 77),
                    if sketch { 1.0 } else { 7.0 },
                );
                p.line(
                    atoms[a].0,
                    atoms[b].0,
                    Color::rgb(149, 158, 175),
                    if sketch { 1.0 } else { 2.0 },
                );
            }
            Primitive::Atom(i) => {
                let (point, _, perspective) = atoms[i];
                let element = structure.atoms[i].element;
                let [r, g, b] = element.render_color();
                let radius = element.render_radius() * scale * perspective;
                if sketch {
                    p.circle(
                        point,
                        radius.max(8.0) * 0.72,
                        SPACE,
                        Some(Color::rgb(r, g, b)),
                    );
                    p.centered(
                        element.symbol(),
                        Rect::new(point.x - 12., point.y - 9., 24., 18.),
                        10.,
                        0.3,
                        Color::rgb(r, g, b),
                    );
                } else {
                    for layer in 0..19 {
                        let position = f64::from(layer) / 19.0;
                        let sheen = 0.42 + position * 0.72;
                        let color = [r, g, b].map(|v| (f64::from(v) * sheen).min(255.0) as u8);
                        p.circle(
                            Point {
                                x: point.x - radius * position * 0.25,
                                y: point.y - radius * position * 0.31,
                            },
                            radius * (1.0 - position * 0.86),
                            Color::rgb(color[0], color[1], color[2]),
                            None,
                        );
                    }
                }
            }
        }
    }
}
