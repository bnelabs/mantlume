use super::{Pack, VECTOR_MAGIC};
use crate::json::Value;
use std::fs;
use std::io::Write;
use std::path::Path;

pub(crate) struct VectorFile {
    bytes: Vec<u8>,
    count: u32,
}

impl VectorFile {
    pub(crate) fn new() -> Self {
        let mut bytes = VECTOR_MAGIC.to_vec();
        bytes.extend(0_u32.to_le_bytes());
        Self { bytes, count: 0 }
    }

    pub(super) fn push(&mut self, lat: f64, lon: f64, attributes: &Value) {
        self.feature(
            self.count + 1,
            [255, 201, 126],
            attributes,
            &[(0, vec![(lon, lat)])],
        );
    }

    pub(crate) fn feature(
        &mut self,
        id: u32,
        color: [u8; 3],
        attributes: &Value,
        parts: &[(u32, Vec<(f64, f64)>)],
    ) {
        self.count += 1;
        let payload = attributes.encode();
        self.bytes.extend(id.to_le_bytes());
        self.bytes.extend([color[0], color[1], color[2], 0]);
        self.bytes.extend((payload.len() as u32).to_le_bytes());
        self.bytes.extend((parts.len() as u32).to_le_bytes());
        self.bytes.extend(payload.as_bytes());
        for (group, coordinates) in parts {
            self.bytes.extend(group.to_le_bytes());
            self.bytes.extend((coordinates.len() as u32).to_le_bytes());
            for (lon, lat) in coordinates {
                self.bytes.extend(lon.to_le_bytes());
                self.bytes.extend(lat.to_le_bytes());
            }
        }
    }

    pub(crate) fn into_bytes(mut self) -> Vec<u8> {
        self.bytes[8..12].copy_from_slice(&self.count.to_le_bytes());
        self.bytes
    }

    pub(super) fn save(
        self,
        destination: &Path,
        id: &str,
        title: &str,
        layer: Value,
    ) -> Result<Pack, String> {
        self.save_with_response(destination, id, title, layer, None)
    }

    pub(super) fn save_with_response(
        self,
        destination: &Path,
        id: &str,
        title: &str,
        layer: Value,
        response: Option<&[u8]>,
    ) -> Result<Pack, String> {
        super::id(&Value::object([("id", id.into())]), "id")?;
        let file = layer
            .get("file")
            .and_then(Value::text)
            .ok_or("Missing layer file.")?;
        let data_path = destination.join(file);
        let manifest_path = destination.join("manifest.json");
        let response_path = if response.is_some() {
            let metadata = layer
                .get("publisher_response")
                .ok_or("Missing original response metadata.")?;
            let name = metadata
                .get("file")
                .and_then(Value::text)
                .ok_or("Missing original response filename.")?;
            if !matches!(
                name,
                super::public_data::RESPONSE_FILE | super::public_data::TABLE_FILE
            ) {
                return Err("Unsupported publisher response filename.".into());
            }
            Some(destination.join(name))
        } else {
            None
        };
        let manifest = Value::object([
            ("id", id.into()),
            ("format", "mantlume-atlas/1".into()),
            ("version", "1.0.0".into()),
            ("title", title.into()),
            ("body", "Earth".into()),
            ("coordinates", "geographic-east-positive".into()),
            ("layers", Value::Array(vec![layer])),
        ]);
        let bytes = self.into_bytes();
        fs::create_dir(destination).map_err(|e| format!("Create a new pack folder: {e}"))?;
        let result = (|| {
            if let Some((path, raw)) = response_path.as_ref().zip(response) {
                crate::export::atomic_write(path, |file| file.write_all(raw))
                    .map_err(|e| e.to_string())?;
            }
            crate::export::atomic_write(&data_path, |file| file.write_all(&bytes))
                .map_err(|e| e.to_string())?;
            crate::export::atomic_write(&manifest_path, |file| {
                writeln!(file, "{}", manifest.encode_pretty())
            })
            .map_err(|e| e.to_string())?;
            let pack = Pack::open(destination)?;
            pack.verify()?;
            Ok(pack)
        })();
        if result.is_err() {
            let _ = fs::remove_file(manifest_path);
            let _ = fs::remove_file(data_path);
            if let Some(path) = response_path {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir(destination);
        }
        result
    }
}

pub(super) type PointFile = VectorFile;
