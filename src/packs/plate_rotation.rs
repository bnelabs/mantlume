use crate::geometry::Vec3;
use std::collections::BTreeMap;

const HEADER: &str =
    "sequence,moving_plate_id,fixed_plate_id,age_ma,pole_latitude_deg,pole_longitude_deg,angle_deg";
const ROUTE_HEADER: &str = "moving_plate_id,first_slot,last_slot,sequence";

#[derive(Clone, Copy, Debug)]
pub(super) struct Rotation {
    w: f64,
    axis: Vec3,
}

impl Rotation {
    const IDENTITY: Self = Self {
        w: 1.0,
        axis: Vec3(0.0, 0.0, 0.0),
    };

    fn from_euler(latitude: f64, longitude: f64, angle: f64) -> Self {
        // The globe uses (x, north, east). The right-handed rotation uses (x, east, north).
        let Vec3(x, north, east) = Vec3::from_geo(latitude, longitude);
        let (sine, cosine) = (0.5 * angle.to_radians()).sin_cos();
        Self {
            w: cosine,
            axis: Vec3(x, east, north) * sine,
        }
    }

    fn normalized(self) -> Self {
        self * self.dot(self).sqrt().recip()
    }

    fn dot(self, other: Self) -> f64 {
        self.w * other.w + self.axis.dot(other.axis)
    }

    fn interpolate(self, mut other: Self, fraction: f64) -> Self {
        let mut cos = self.dot(other);
        if cos < 0.0 {
            other = other * -1.0;
            cos = -cos;
        }
        // PyGPlates 1.0 keeps the younger pole between nearly coincident rotations.
        if 1.0 - cos <= 1e-12 {
            return self;
        }
        let angle = cos.clamp(-1.0, 1.0).acos();
        let unit = angle.sin().recip();
        (self * (((1.0 - fraction) * angle).sin() * unit)
            + other * ((fraction * angle).sin() * unit))
            .normalized()
    }

    fn compose(self, right: Self) -> Self {
        Self {
            w: self.w * right.w - self.axis.dot(right.axis),
            axis: right.axis * self.w + self.axis * right.w + self.axis.cross(right.axis),
        }
        .normalized()
    }

    pub(super) fn apply(self, point: Vec3) -> Vec3 {
        let Vec3(x, north, east) = point;
        let unit_point = Vec3(x, east, north);
        let perpendicular = self.axis.cross(unit_point) * 2.0;
        let Vec3(x, east, north) =
            unit_point + perpendicular * self.w + self.axis.cross(perpendicular);
        Vec3(x, north, east)
    }

    pub(super) fn inverse(self) -> Self {
        Self {
            w: self.w,
            axis: self.axis * -1.0,
        }
    }

    pub(super) fn stage_to(self, younger: Self) -> Option<(f64, f64, f64)> {
        let inverse = Self {
            w: self.w,
            axis: self.axis * -1.0,
        };
        let mut stage = younger.compose(inverse);
        if stage.w < 0.0 {
            stage = stage * -1.0;
        }
        let amount = stage.axis.norm();
        if amount <= 1e-14 {
            return None;
        }
        let Vec3(x, east, north) = stage.axis / amount;
        let (lat, lon) = Vec3(x, north, east).geo();
        Some((lat, lon, (2.0 * amount.atan2(stage.w)).to_degrees()))
    }
}

impl std::ops::Add for Rotation {
    type Output = Self;

    fn add(self, right: Self) -> Self {
        Self {
            w: self.w + right.w,
            axis: self.axis + right.axis,
        }
    }
}

impl std::ops::Mul<f64> for Rotation {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        Self {
            w: self.w * scale,
            axis: self.axis * scale,
        }
    }
}

struct Pole {
    age: f64,
    rotation: Rotation,
}

struct Sequence {
    id: u32,
    moving: u32,
    fixed: u32,
    poles: Vec<Pole>,
}

#[derive(Debug)]
pub(super) struct Link {
    pub(super) sequence: u32,
    pub(super) moving: u32,
    pub(super) fixed: u32,
    pub(super) younger: f64,
    pub(super) older: f64,
}

impl Sequence {
    fn sample(&self, age: f64) -> Option<(Rotation, Link)> {
        let lower = self.poles.first()?;
        let upper = self.poles.last()?;
        if age < lower.age || age > upper.age {
            return None;
        }
        let index = self.poles.partition_point(|pole| pole.age < age);
        let high = &self.poles[index];
        let (rotation, younger) = if high.age == age {
            (high.rotation, high.age)
        } else {
            let low = &self.poles[index - 1];
            (
                low.rotation
                    .interpolate(high.rotation, (age - low.age) / (high.age - low.age)),
                low.age,
            )
        };
        Some((
            rotation,
            Link {
                sequence: self.id,
                moving: self.moving,
                fixed: self.fixed,
                younger,
                older: high.age,
            },
        ))
    }
}

pub(super) struct Rotations {
    sequences: BTreeMap<u32, Sequence>,
    routes: BTreeMap<u32, Vec<Span>>,
    cuts: Vec<f64>,
}

struct Span {
    first: usize,
    last: usize,
    sequence: u32,
}

impl Rotations {
    pub(super) fn read(bytes: &[u8], route_bytes: &[u8], cuts: Vec<f64>) -> Result<Self, String> {
        let mut lines = std::str::from_utf8(bytes)
            .map_err(|_| "Rotation table uses UTF-8.")?
            .lines();
        if lines.next() != Some(HEADER) {
            return Err("Unexpected rotation table columns.".into());
        }
        let mut sequences = BTreeMap::<u32, Sequence>::new();
        let mut last = None;
        for (index, line) in lines.enumerate() {
            let invalid = || {
                format!(
                    "Invalid published pole at rotation table row {}.",
                    index + 2
                )
            };
            let columns: Vec<_> = line.split(',').collect();
            let &[name, mover, parent, time, lat, lon, angle] = columns.as_slice() else {
                return Err(invalid());
            };
            let integer = |s: &str| s.parse::<u32>().map_err(|_| invalid());
            let number = |s: &str| s.parse::<f64>().map_err(|_| invalid());
            let (id, moving, fixed) = (integer(name)?, integer(mover)?, integer(parent)?);
            let (age, lat, lon, angle) =
                (number(time)?, number(lat)?, number(lon)?, number(angle)?);
            if !age.is_finite()
                || age < 0.0
                || !angle.is_finite()
                || !super::valid_coordinate(lat, lon)
                || moving == fixed
            {
                return Err(invalid());
            }
            if last != Some(id) {
                if last.is_some_and(|previous| previous >= id) {
                    return Err(invalid());
                }
                sequences.insert(
                    id,
                    Sequence {
                        id,
                        moving,
                        fixed,
                        poles: Vec::new(),
                    },
                );
                last = Some(id);
            }
            let sequence = sequences
                .get_mut(&id)
                .filter(|s| s.moving == moving && s.fixed == fixed)
                .ok_or_else(invalid)?;
            if sequence.poles.last().is_some_and(|pole| pole.age >= age) {
                return Err(invalid());
            }
            sequence.poles.push(Pole {
                age,
                rotation: Rotation::from_euler(lat, lon, angle),
            });
        }
        if sequences.is_empty() {
            return Err("The rotation table contains no poles.".into());
        }
        let routes = Self::read_routes(route_bytes, &sequences, &cuts)?;
        Ok(Self {
            sequences,
            routes,
            cuts,
        })
    }

    fn read_routes(
        bytes: &[u8],
        sequences: &BTreeMap<u32, Sequence>,
        cuts: &[f64],
    ) -> Result<BTreeMap<u32, Vec<Span>>, String> {
        let mut lines = std::str::from_utf8(bytes)
            .map_err(|_| "Rotation routes use UTF-8.")?
            .lines();
        if lines.next() != Some(ROUTE_HEADER) {
            return Err("Unexpected rotation route columns.".into());
        }
        let mut routes = BTreeMap::<u32, Vec<Span>>::new();
        for (index, line) in lines.enumerate() {
            let invalid = || format!("Invalid published rotation route at row {}.", index + 2);
            let columns: Vec<_> = line.split(',').collect();
            let &[moving, first, last, index] = columns.as_slice() else {
                return Err(invalid());
            };
            let moving = moving.parse::<u32>().map_err(|_| invalid())?;
            let first = first.parse::<usize>().map_err(|_| invalid())?;
            let last = last.parse::<usize>().map_err(|_| invalid())?;
            let sequence = index.parse::<u32>().map_err(|_| invalid())?;
            let poles = &sequences
                .get(&sequence)
                .filter(|s| s.moving == moving)
                .ok_or_else(invalid)?
                .poles;
            let spans = routes.entry(moving).or_default();
            if first > last
                || last / 2 + (last % 2) >= cuts.len()
                || spans.last().is_some_and(|span| span.last >= first)
                || cuts[first / 2] < poles[0].age
                || cuts[last / 2 + (last % 2)] > poles[poles.len() - 1].age
            {
                return Err(invalid());
            }
            spans.push(Span {
                first,
                last,
                sequence,
            });
        }
        if routes.is_empty() {
            return Err("The rotation route table contains no supported plates.".into());
        }
        Ok(routes)
    }

    pub(super) fn moving_plates(&self) -> usize {
        self.routes.len()
    }

    pub(super) fn total(
        &self,
        age: f64,
        mut plate: u32,
        anchor: u32,
    ) -> Option<(Rotation, Vec<Link>)> {
        let cut = self.cuts.partition_point(|value| *value < age);
        let slot = if *self.cuts.get(cut)? == age {
            cut * 2
        } else {
            cut.checked_mul(2)?.checked_sub(1)?
        };
        let mut links: Vec<Link> = Vec::new();
        let mut total = Rotation::IDENTITY;
        while plate != anchor {
            if links.iter().any(|edge| edge.moving == plate) {
                return None;
            }
            let spans = self.routes.get(&plate)?;
            let span = spans.get(spans.partition_point(|span| span.last < slot))?;
            if slot < span.first {
                return None;
            }
            let (rotation, link) = self.sequences.get(&span.sequence)?.sample(age)?;
            plate = link.fixed;
            total = rotation.compose(total);
            links.push(link);
        }
        Some((total, links))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_rotations_follow_two_edges_and_refuse_missing_ages() {
        let values = format!(
            "{HEADER}\n1,12,4,0,90,0,0\n1,12,4,20,90,0,60\n2,4,0,0,0,0,0\n2,4,0,20,0,0,120\n"
        );
        let routes = format!("{ROUTE_HEADER}\n4,0,2,2\n12,0,2,1\n");
        let atlas = Rotations::read(values.as_bytes(), routes.as_bytes(), vec![0.0, 20.0]).unwrap();
        let (total, chain) = atlas.total(10.0, 12, 0).unwrap();
        let point = total.apply(Vec3::from_geo(0.0, 0.0));
        let first = Rotation::from_euler(90.0, 0.0, 30.0).apply(Vec3::from_geo(0.0, 0.0));
        let control = Rotation::from_euler(0.0, 0.0, 60.0).apply(first);
        assert!((point - control).norm() < 1e-14);
        assert!((first.geo().1 - 30.0).abs() < 1e-12);
        assert_eq!(
            (chain[0].moving, chain[0].fixed, chain[1].fixed),
            (12, 4, 0)
        );
        assert!(atlas.total(20.01, 12, 0).is_none());
        assert!(atlas.total(0.0, 99, 0).is_none());
    }
}
