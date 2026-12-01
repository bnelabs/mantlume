use super::ffi::{Color, Painter, Point, Rect};
use super::scene::Projection;
use crate::geometry::{Camera, Vec3};
use crate::packs::{Extent, Kind, Vector};

fn viewport(camera: Camera, region: Rect, radius: f64) -> Vec<Extent> {
    let angular_radius = (region.w().hypot(region.h()) * 0.5 / radius).min(1.).asin();
    let width = angular_radius.to_degrees() + 0.05;
    if width >= 75. {
        return vec![Extent::WORLD];
    }
    let south = (camera.latitude - width).max(-90.);
    let north = (camera.latitude + width).min(90.);
    if south <= -90. || north >= 90. {
        return vec![Extent {
            south,
            north,
            ..Extent::WORLD
        }];
    }
    let lambda = (angular_radius.sin() / camera.latitude.to_radians().cos())
        .min(1.)
        .asin()
        .to_degrees()
        + 0.05;
    let west = camera.longitude - lambda;
    let east = camera.longitude + lambda;
    if west < -180. {
        vec![
            Extent {
                west: -180.,
                east,
                south,
                north,
            },
            Extent {
                west: west + 360.,
                east: 180.,
                south,
                north,
            },
        ]
    } else if east > 180. {
        vec![
            Extent {
                west,
                east: 180.,
                south,
                north,
            },
            Extent {
                west: -180.,
                east: east - 360.,
                south,
                north,
            },
        ]
    } else {
        vec![Extent {
            west,
            east,
            south,
            north,
        }]
    }
}

pub fn draw(
    painter: &Painter,
    map: Projection,
    camera: Camera,
    region: Rect,
    vector: &Vector,
    dragging: bool,
) {
    let views = viewport(camera, region, map.radius);
    let fine = camera.zoom >= 7.0 && !dragging;
    let ring_budget = if fine {
        80_000
    } else if dragging {
        350
    } else {
        2_300
    };
    for feature in vector.visible(&views) {
        let [r, g, b] = feature.color;
        match vector.kind {
            Kind::Areas => {
                for polygon in feature.parts.chunk_by(|a, b| a.group == b.group) {
                    let rings = polygon
                        .iter()
                        .filter(|part| views.iter().any(|view| part.extent.intersects(*view)))
                        .filter_map(|part| {
                            let projected_size = (part.extent.east - part.extent.west)
                                .max(part.extent.north - part.extent.south)
                                .to_radians()
                                * map.radius;
                            if projected_size < 0.85 && !fine {
                                return None;
                            }
                            let samples = vector
                                .coordinates(part)
                                .step_by(part.count.div_ceil(ring_budget).max(1))
                                .map(|(lon, lat)| map.project_plane(Vec3::from_geo(lat, lon)))
                                .collect::<Vec<_>>();
                            clip_ring(&samples, map)
                        })
                        .collect::<Vec<_>>();
                    if !rings.is_empty() {
                        painter.fill_rings(&rings, Color(r, g, b, 154));
                        if fine {
                            for ring in rings {
                                painter.path(
                                    ring.iter().copied().chain(ring.first().copied()).map(Some),
                                    Color(41, 49, 56, 193),
                                    0.65,
                                );
                            }
                        }
                    }
                }
            }
            Kind::Lines => {
                for part in &feature.parts {
                    if !views.iter().any(|view| part.extent.intersects(*view)) {
                        continue;
                    }
                    painter.path(
                        vector
                            .coordinates(part)
                            .step_by(part.count.div_ceil(ring_budget).max(1))
                            .map(|(lon, lat)| map.project(Vec3::from_geo(lat, lon))),
                        Color(r, g, b, 221),
                        if fine { 1.2 } else { 0.72 },
                    );
                }
            }
            Kind::Points => {
                for part in &feature.parts {
                    for (lon, lat) in vector.coordinates(part) {
                        if let Some(point) = map.project(Vec3::from_geo(lat, lon))
                            && region.contains(point)
                        {
                            painter.circle(
                                point,
                                if fine { 2.8 } else { 1.05 },
                                Color(r, g, b, 210),
                                None,
                            );
                        }
                    }
                }
            }
            Kind::Grid => {}
        }
    }
}

fn clip_ring(samples: &[(f64, f64, f64)], map: Projection) -> Option<Vec<Point>> {
    if samples.len() < 3 {
        return None;
    }
    let first = samples.iter().position(|(_, _, depth)| *depth >= 0.)?;
    let begin = samples[first];
    let screen = |x: f64, y: f64| Point {
        x: map.center.x + x * map.radius,
        y: map.center.y + y * map.radius,
    };
    let mut result = vec![screen(begin.0, begin.1)];
    let mut exit = None::<f64>;
    let mut previous = begin;
    for offset in 1..=samples.len() {
        let current = samples[(first + offset) % samples.len()];
        let front = current.2 >= 0.;
        if front != (previous.2 >= 0.) {
            let t = previous.2 / (previous.2 - current.2);
            let px = previous.0 + (current.0 - previous.0) * t;
            let py = previous.1 + (current.1 - previous.1) * t;
            let angle = py.atan2(px);
            if front {
                if let Some(start) = exit.take() {
                    let delta = (angle - start + std::f64::consts::PI)
                        .rem_euclid(std::f64::consts::TAU)
                        - std::f64::consts::PI;
                    let segments = ((delta.abs() * 26.).ceil() as usize).max(1);
                    for i in 1..=segments {
                        let theta = start + delta * i as f64 / segments as f64;
                        result.push(screen(theta.cos(), theta.sin()));
                    }
                }
            } else {
                exit = Some(angle);
                result.push(screen(angle.cos(), angle.sin()));
            }
        }
        if front {
            result.push(screen(current.0, current.1));
        }
        previous = current;
    }
    (result.len() >= 4).then_some(result)
}
