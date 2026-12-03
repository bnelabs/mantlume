use super::plate_rotation::Rotations;
use super::plate_topology::Snapshot;
use super::{FileStamp, MIB, read_stamped_file, required, sha256, valid_coordinate};
use crate::geometry::Vec3;
use crate::json::{self, Value};
use std::path::{Component, Path, PathBuf};

mod kinematics;

const MODEL_FORMAT: &str = "mantlume-plate-model/1";
pub(crate) const REQUEST_FORMAT: &str = "mantlume-plate-point-request/1";
const ALGORITHM: &str = "mantlume-finite-plate-rotation/1";
const MAX_POINTS: usize = 12_000;

pub(crate) struct Model {
    folder: PathBuf,
    anchor: u32,
    first: u32,
    last: u32,
    rotations: Rotations,
    rotation_files: [StampedFile; 2],
    frames: Vec<FilePin>,
    metadata: Value,
}

struct FilePin {
    filename: String,
    sha256: String,
}

struct StampedFile {
    declared_path: PathBuf,
    path: PathBuf,
    stamp: FileStamp,
    limit: u64,
}

impl StampedFile {
    fn is_current(&self) -> bool {
        self.declared_path
            .canonicalize()
            .is_ok_and(|path| path == self.path)
            && self.stamp.matches(&self.path, self.limit)
    }
}

impl FilePin {
    fn read(value: &Value) -> Result<Self, String> {
        let name = required(value, "file")?;
        let relative = Path::new(name);
        if relative.file_name() != Some(relative.as_os_str())
            || !matches!(relative.components().next(), Some(Component::Normal(_)))
        {
            return Err("Place each plate model data file beside the manifest.".into());
        }
        Ok(Self {
            filename: name.into(),
            sha256: digest(value, "sha256")?.into(),
        })
    }

    fn bytes(&self, folder: &Path, limit: u64) -> Result<(Vec<u8>, StampedFile), String> {
        let declared_path = folder.join(&self.filename);
        let path = declared_path
            .canonicalize()
            .map_err(|err| format!("{}: {err}", self.filename))?;
        if path.parent() != Some(folder) {
            return Err("Keep plate model files inside the pack folder.".into());
        }
        let stamp = FileStamp::read(&path, limit)?;
        let bytes = read_stamped_file(&path, &stamp, limit)?;
        if sha256::hex(&bytes) != self.sha256 {
            return Err(format!(
                "Plate model file {} differs from its SHA-256 pin.",
                self.filename
            ));
        }
        Ok((
            bytes,
            StampedFile {
                declared_path,
                path,
                stamp,
                limit,
            },
        ))
    }
}

pub(super) fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match value.get(key) {
        Some(Value::Array(items)) => Ok(items),
        _ => Err(format!("Expected a {key} array.")),
    }
}

fn number(value: &Value, key: &str) -> Result<f64, String> {
    value
        .get(key)
        .and_then(Value::number)
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("Expected a finite number for {key}."))
}

pub(crate) fn integer(value: &Value, key: &str) -> Result<u32, String> {
    let n = number(value, key)?;
    if n < 0.0 || n > u32::MAX as f64 || n.fract() != 0.0 {
        return Err(format!("Expected a nonnegative whole number for {key}."));
    }
    Ok(n as u32)
}

fn digest<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    required(value, key).and_then(|text| {
        (text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        .then_some(text)
        .ok_or_else(|| format!("Expected a lowercase SHA-256 digest for {key}."))
    })
}

fn member<'a>(value: &'a Value, key: &str) -> Result<&'a Value, String> {
    value.get(key).ok_or_else(|| format!("Expected {key}."))
}

impl Model {
    pub(super) fn read(entry: &Value, folder: &Path) -> Result<Self, String> {
        if required(entry, "format")? != MODEL_FORMAT {
            return Err(format!("Expected {MODEL_FORMAT}."));
        }
        let anchor = integer(entry, "anchor_plate_id")?;
        let (first, last) = (integer(entry, "min_age_ma")?, integer(entry, "max_age_ma")?);
        if !(first < last && last <= 4600 && integer(entry, "snapshot_interval_ma")? == 1) {
            return Err("Plate model snapshots require a bounded range at 1 Ma intervals.".into());
        }
        let listed = array(entry, "snapshots")?;
        if listed.len() != (last - first + 1) as usize {
            return Err(
                "Plate model manifest must list every whole-Ma snapshot within the range.".into(),
            );
        }
        let frames = (first..=last)
            .zip(listed)
            .map(|(age, snapshot)| {
                if integer(snapshot, "age_ma")? != age {
                    return Err("List plate model snapshots in increasing age order.".into());
                }
                FilePin::read(snapshot)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let cuts: Vec<_> = array(entry, "route_events_ma")?
            .iter()
            .map(|value| {
                value
                    .number()
                    .filter(|n| n.is_finite())
                    .ok_or("Route cuts require finite ages.")
            })
            .collect::<Result<_, _>>()?;
        if cuts.first() != Some(&(first as f64))
            || cuts.last() != Some(&(last as f64))
            || cuts.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("Route cuts must increase across the full plate model range.".into());
        }
        let provenance = [
            "source",
            "source_url",
            "paper_url",
            "license",
            "license_url",
            "frame",
            "reference_engine",
        ]
        .into_iter()
        .map(|key| Ok((key, required(entry, key)?.into())));
        let mut fields = provenance.collect::<Result<Vec<_>, String>>()?;
        let source_files = member(entry, "source_members_sha256")?;
        let Value::Object(members) = source_files else {
            return Err("List hashes for the publisher files used by the plate model.".into());
        };
        if members.is_empty() {
            return Err("List hashes for the publisher files used by the plate model.".into());
        }
        let source_members = Value::object(
            members
                .keys()
                .map(|name| Ok((name.as_str(), digest(source_files, name)?.into())))
                .collect::<Result<Vec<_>, String>>()?,
        );
        let cut_count = cuts.len();
        let coordinate_decimals = integer(entry, "coordinate_decimals")?;
        if coordinate_decimals > 12 {
            return Err("Topology resolution metadata must use 0–12 decimal places.".into());
        }
        let poles = FilePin::read(member(entry, "rotation_poles")?)?;
        let routes = FilePin::read(member(entry, "rotation_routes")?)?;
        let (pole_bytes, pole_file) = poles.bytes(folder, 32 * MIB)?;
        let (route_bytes, route_file) = routes.bytes(folder, 8 * MIB)?;
        let rotations = Rotations::read(&pole_bytes, &route_bytes, cuts)?;
        fields.extend([
            ("format", MODEL_FORMAT.into()),
            ("algorithm", ALGORITHM.into()),
            ("anchor_plate_id", (anchor as f64).into()),
            ("min_age_ma", (first as f64).into()),
            ("max_age_ma", (last as f64).into()),
            ("snapshot_interval_ma", 1.0.into()),
            ("snapshots", (frames.len() as f64).into()),
            ("coordinate_decimals", (coordinate_decimals as f64).into()),
            ("route_age_cuts", (cut_count as f64).into()),
            ("moving_plates", (rotations.moving_plates() as f64).into()),
            (
                "source_archive_sha256",
                digest(entry, "source_archive_sha256")?.into(),
            ),
            ("source_members_sha256", source_members),
            ("rotation_poles_sha256", poles.sha256.into()),
            ("rotation_routes_sha256", routes.sha256.into()),
        ]);
        Ok(Self {
            folder: folder.to_path_buf(),
            anchor,
            first,
            last,
            rotations,
            rotation_files: [pole_file, route_file],
            frames,
            metadata: Value::object(fields),
        })
    }

    pub(crate) fn metadata(&self) -> &Value {
        &self.metadata
    }

    pub(super) fn is_current(&self) -> bool {
        self.rotation_files.iter().all(StampedFile::is_current)
    }

    pub(crate) fn age_range(&self) -> std::ops::RangeInclusive<u32> {
        self.first..=self.last
    }

    pub(crate) fn present_plate(
        &self,
        latitude: f64,
        longitude: f64,
    ) -> Result<Option<(u32, &str)>, String> {
        if !self.age_range().contains(&0) {
            return Ok(None);
        }
        let (_, frame, pin) = self.read_frame(0)?;
        Ok(
            super::plate_topology::containing_plate(&frame, Vec3::from_geo(latitude, longitude))?
                .map(|plate| (plate, pin)),
        )
    }

    pub(crate) fn apwp_pole(&self, plate_id: u32, age_ma: f64) -> Option<(f64, f64)> {
        if !((self.first as f64)..=(self.last as f64)).contains(&age_ma) {
            return None;
        }
        self.rotations
            .total(age_ma, plate_id, self.anchor)
            .map(|(rotation, _)| rotation.inverse().apply(Vec3::from_geo(90.0, 0.0)).geo())
    }

    fn read_frame(&self, age: u32) -> Result<(Snapshot, Value, &str), String> {
        if !self.age_range().contains(&age) {
            return Err(format!(
                "Choose a whole-Ma snapshot between {} and {} Ma.",
                self.first, self.last
            ));
        }
        let file = &self.frames[(age - self.first) as usize];
        let (bytes, _) = file.bytes(&self.folder, 12 * MIB)?;
        let value = json::parse(
            std::str::from_utf8(&bytes).map_err(|_| "Plate model snapshots use UTF-8.")?,
        )?;
        let snapshot = Snapshot::read(&value, age, self.anchor)?;
        Ok((snapshot, value, &file.sha256))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn snapshot(&self, age: u32) -> Result<Snapshot, String> {
        self.read_frame(age).map(|(snapshot, _, _)| snapshot)
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        for age in self.age_range() {
            self.read_frame(age)
                .map_err(|error| format!("Snapshot {age} Ma: {error}"))?;
        }
        Ok(())
    }

    pub(crate) fn topology_report(
        &self,
        age: u32,
        geometry: bool,
        pack_pin: &Value,
    ) -> Result<Value, String> {
        let (snapshot, frame, pin) = self.read_frame(age)?;
        let mut fields = vec![
            ("format", "mantlume-plate-topology-report/1".into()),
            ("pack", pack_pin.clone()),
            ("model", self.metadata.clone()),
            ("snapshot_sha256", pin.into()),
            ("statistics", snapshot.summary()),
        ];
        if geometry {
            fields.push(("geometry", frame));
        }
        Ok(Value::object(fields))
    }

    pub(crate) fn reconstruct(&self, request: &Value, pack_pin: &Value) -> Result<Value, String> {
        if required(request, "format")? != REQUEST_FORMAT {
            return Err(format!("Expected {REQUEST_FORMAT}."));
        }
        let points = array(request, "points")?;
        if points.is_empty() || points.len() > MAX_POINTS {
            return Err(format!(
                "Send between 1 and {MAX_POINTS} points per request."
            ));
        }
        let points = points
            .iter()
            .enumerate()
            .map(|(index, point)| {
                self.reconstruct_point(point)
                    .map_err(|error| format!("Point {}: {error}", index + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Value::object([
            ("format", "mantlume-plate-point-result/1".into()),
            ("pack", pack_pin.clone()),
            ("model", self.metadata.clone()),
            (
                "coordinates",
                "latitude and east longitude in decimal degrees".into(),
            ),
            ("present_day_source_coordinates_retained", Value::Bool(true)),
            ("points", Value::Array(points)),
        ]))
    }

    fn reconstruct_point(&self, point: &Value) -> Result<Value, String> {
        let (lat, lon, age) = (
            number(point, "latitude")?,
            number(point, "longitude")?,
            number(point, "age_ma")?,
        );
        if !valid_coordinate(lat, lon) {
            return Err("Use latitude ±90° and east longitude ±180°.".into());
        }
        if !((self.first as f64)..=(self.last as f64)).contains(&age) {
            return Err(format!(
                "Requested age must be within {}–{} Ma.",
                self.first, self.last
            ));
        }
        let plate = integer(point, "plate_id")?;
        let (status, coordinate, route) = match self.rotations.total(age, plate, self.anchor) {
            Some((rotation, path)) => {
                let (lat, lon) = rotation.apply(Vec3::from_geo(lat, lon)).geo();
                let chain = path
                    .into_iter()
                    .map(|link| {
                        Value::object([
                            ("source_sequence", (link.sequence as f64).into()),
                            ("moving_plate_id", (link.moving as f64).into()),
                            ("fixed_plate_id", (link.fixed as f64).into()),
                            ("younger_pole_ma", link.younger.into()),
                            ("older_pole_ma", link.older.into()),
                        ])
                    })
                    .collect();
                (
                    "reconstructed",
                    Value::object([("latitude", lat.into()), ("longitude", lon.into())]),
                    Value::Array(chain),
                )
            }
            None => ("no_rotation_path", Value::Null, Value::Array(Vec::new())),
        };
        Ok(Value::object([
            ("input", point.clone()),
            ("status", status.into()),
            ("reconstructed", coordinate),
            ("plate_chain", route),
        ]))
    }
}
