//! SHA-256-pinned NTv2 binary horizontal datum shift grids (.gsb).

use crate::packs::{read_at_most, sha256_hex};
use std::path::Path;

const MAX_NTV2_BYTES: u64 = 64 * 1024 * 1024;
const RECORD_BYTES: usize = 16;
const OVERVIEW_RECORDS: usize = 11;
const SUBGRID_RECORDS: usize = 11;
const ARCSEC_PER_DEG: f64 = 3600.0;

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn u32(self, bytes: &[u8]) -> Result<u32, String> {
        let raw: [u8; 4] = bytes
            .try_into()
            .map_err(|_| "Truncated NTv2 32-bit integer.".to_string())?;
        Ok(match self {
            Self::Little => u32::from_le_bytes(raw),
            Self::Big => u32::from_be_bytes(raw),
        })
    }

    fn f32(self, bytes: &[u8]) -> Result<f32, String> {
        let raw: [u8; 4] = bytes
            .try_into()
            .map_err(|_| "Truncated NTv2 32-bit float.".to_string())?;
        Ok(match self {
            Self::Little => f32::from_le_bytes(raw),
            Self::Big => f32::from_be_bytes(raw),
        })
    }

    fn f64(self, bytes: &[u8]) -> Result<f64, String> {
        let raw: [u8; 8] = bytes
            .try_into()
            .map_err(|_| "Truncated NTv2 64-bit float.".to_string())?;
        Ok(match self {
            Self::Little => f64::from_le_bytes(raw),
            Self::Big => f64::from_be_bytes(raw),
        })
    }
}

#[derive(Clone, Debug)]
struct Subgrid {
    name: String,
    parent: String,
    s_lat_sec: f64,
    n_lat_sec: f64,
    e_long_west_sec: f64,
    w_long_west_sec: f64,
    lat_inc_sec: f64,
    long_inc_sec: f64,
    cols: usize,
    rows: usize,
    nodes: Vec<[f32; 4]>,
}

impl Subgrid {
    fn contains(&self, lat_sec: f64, west_lon_sec: f64) -> bool {
        lat_sec >= self.s_lat_sec
            && lat_sec <= self.n_lat_sec
            && west_lon_sec >= self.e_long_west_sec
            && west_lon_sec <= self.w_long_west_sec
    }

    fn interpolate(&self, lat_sec: f64, west_lon_sec: f64) -> Result<[f64; 4], String> {
        if !self.contains(lat_sec, west_lon_sec) {
            return Err("Coordinate lies outside NTv2 sub-grid bounds.".into());
        }
        let row_pos = (lat_sec - self.s_lat_sec) / self.lat_inc_sec;
        let col_pos = (west_lon_sec - self.e_long_west_sec) / self.long_inc_sec;
        let r0 = (row_pos.floor() as usize).min(self.rows.saturating_sub(2));
        let c0 = (col_pos.floor() as usize).min(self.cols.saturating_sub(2));
        let dr = (row_pos - r0 as f64).clamp(0.0, 1.0);
        let dc = (col_pos - c0 as f64).clamp(0.0, 1.0);

        let i00 = r0 * self.cols + c0;
        let i01 = i00 + 1;
        let i10 = (r0 + 1) * self.cols + c0;
        let i11 = i10 + 1;

        let n00 = self.nodes[i00];
        let n01 = self.nodes[i01];
        let n10 = self.nodes[i10];
        let n11 = self.nodes[i11];

        let mut out = [0.0_f64; 4];
        for axis in 0..4 {
            let bottom = (1.0 - dc) * f64::from(n00[axis]) + dc * f64::from(n01[axis]);
            let top = (1.0 - dc) * f64::from(n10[axis]) + dc * f64::from(n11[axis]);
            out[axis] = (1.0 - dr) * bottom + dr * top;
        }
        Ok(out)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Ntv2Grid {
    pub(crate) sha256: String,
    pub(crate) system_from: String,
    pub(crate) system_to: String,
    subgrids: Vec<Subgrid>,
}

#[derive(Clone, Debug)]
pub(crate) struct Ntv2ShiftResult {
    pub(crate) latitude_deg: f64,
    pub(crate) longitude_deg: f64,
    pub(crate) subgrid: String,
    pub(crate) lat_accuracy_arcsec: f64,
    pub(crate) lon_accuracy_arcsec: f64,
}

fn record_label(bytes: &[u8], offset: usize) -> Result<String, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or("Truncated NTv2 record key.")?;
    Ok(String::from_utf8_lossy(slice).trim().to_string())
}

fn record_text(bytes: &[u8], offset: usize) -> Result<String, String> {
    let slice = bytes
        .get(offset + 8..offset + 16)
        .ok_or("Truncated NTv2 text record.")?;
    Ok(String::from_utf8_lossy(slice).trim().to_string())
}

fn record_u32(bytes: &[u8], offset: usize, endian: Endian) -> Result<u32, String> {
    let slice = bytes
        .get(offset + 8..offset + 12)
        .ok_or("Truncated NTv2 integer record.")?;
    endian.u32(slice)
}

fn record_f64(bytes: &[u8], offset: usize, endian: Endian) -> Result<f64, String> {
    let slice = bytes
        .get(offset + 8..offset + 16)
        .ok_or("Truncated NTv2 double record.")?;
    let val = endian.f64(slice)?;
    if !val.is_finite() {
        return Err("Non-finite floating-point value in NTv2 header.".into());
    }
    Ok(val)
}

impl Ntv2Grid {
    pub(crate) fn from_pinned_path(path: &Path, expected_sha256: &str) -> Result<Self, String> {
        let bytes = read_at_most(path, MAX_NTV2_BYTES)?;
        Self::from_bytes(&bytes, expected_sha256)
    }

    pub(crate) fn from_bytes(bytes: &[u8], expected_sha256: &str) -> Result<Self, String> {
        let actual = sha256_hex(bytes);
        if actual != expected_sha256 {
            return Err("NTv2 grid bytes differ from the specified SHA-256.".into());
        }
        if bytes.len() < OVERVIEW_RECORDS * RECORD_BYTES {
            return Err("NTv2 file is shorter than an overview header.".into());
        }
        if record_label(bytes, 0)? != "NUM_OREC" {
            return Err("Invalid NTv2 header: missing NUM_OREC.".into());
        }
        let le_val = Endian::Little.u32(&bytes[8..12])?;
        let be_val = Endian::Big.u32(&bytes[8..12])?;
        let endian = if le_val == 11 {
            Endian::Little
        } else if be_val == 11 {
            Endian::Big
        } else {
            return Err("Unsupported NTv2 header endianness or NUM_OREC != 11.".into());
        };

        let mut num_file = 0usize;
        let mut system_from = String::new();
        let mut system_to = String::new();
        for idx in 0..OVERVIEW_RECORDS {
            let off = idx * RECORD_BYTES;
            let key = record_label(bytes, off)?;
            match key.as_str() {
                "NUM_SREC" => {
                    if record_u32(bytes, off, endian)? != SUBGRID_RECORDS as u32 {
                        return Err("Unsupported NTv2 NUM_SREC != 11.".into());
                    }
                }
                "NUM_FILE" => num_file = record_u32(bytes, off, endian)? as usize,
                "SYSTEM_F" => system_from = record_text(bytes, off)?,
                "SYSTEM_T" => system_to = record_text(bytes, off)?,
                _ => {}
            }
        }
        if num_file == 0 || num_file > 4096 {
            return Err("NTv2 NUM_FILE must be between 1 and 4096.".into());
        }

        let mut cursor = OVERVIEW_RECORDS * RECORD_BYTES;
        let mut subgrids = Vec::with_capacity(num_file);
        for _ in 0..num_file {
            if cursor + SUBGRID_RECORDS * RECORD_BYTES > bytes.len() {
                return Err("Truncated NTv2 sub-grid header.".into());
            }
            let mut name = String::new();
            let mut parent = String::new();
            let mut s_lat_sec = 0.0;
            let mut n_lat_sec = 0.0;
            let mut e_long_west_sec = 0.0;
            let mut w_long_west_sec = 0.0;
            let mut lat_inc_sec = 0.0;
            let mut long_inc_sec = 0.0;
            let mut gs_count = 0usize;
            for idx in 0..SUBGRID_RECORDS {
                let off = cursor + idx * RECORD_BYTES;
                match record_label(bytes, off)?.as_str() {
                    "SUB_NAME" => name = record_text(bytes, off)?,
                    "PARENT" => parent = record_text(bytes, off)?,
                    "S_LAT" => s_lat_sec = record_f64(bytes, off, endian)?,
                    "N_LAT" => n_lat_sec = record_f64(bytes, off, endian)?,
                    "E_LONG" => e_long_west_sec = record_f64(bytes, off, endian)?,
                    "W_LONG" => w_long_west_sec = record_f64(bytes, off, endian)?,
                    "LAT_INC" => lat_inc_sec = record_f64(bytes, off, endian)?,
                    "LONG_INC" => long_inc_sec = record_f64(bytes, off, endian)?,
                    "GS_COUNT" => gs_count = record_u32(bytes, off, endian)? as usize,
                    _ => {}
                }
            }
            cursor += SUBGRID_RECORDS * RECORD_BYTES;
            if lat_inc_sec <= 0.0
                || long_inc_sec <= 0.0
                || n_lat_sec <= s_lat_sec
                || w_long_west_sec <= e_long_west_sec
            {
                return Err(format!(
                    "Invalid NTv2 sub-grid bounds or spacing in {name}."
                ));
            }
            let rows = ((n_lat_sec - s_lat_sec) / lat_inc_sec).round() as usize + 1;
            let cols = ((w_long_west_sec - e_long_west_sec) / long_inc_sec).round() as usize + 1;
            if rows < 2 || cols < 2 || rows.saturating_mul(cols) != gs_count {
                return Err(format!(
                    "NTv2 sub-grid {name} GS_COUNT ({gs_count}) disagrees with {rows}x{cols}."
                ));
            }
            let node_bytes = gs_count
                .checked_mul(RECORD_BYTES)
                .ok_or("NTv2 node byte count overflow.")?;
            let end = cursor
                .checked_add(node_bytes)
                .filter(|&end| end <= bytes.len())
                .ok_or("Truncated NTv2 shift records.")?;
            let mut nodes = Vec::with_capacity(gs_count);
            for chunk in bytes[cursor..end].as_chunks::<RECORD_BYTES>().0 {
                let dlat = endian.f32(&chunk[0..4])?;
                let dlon = endian.f32(&chunk[4..8])?;
                let alat = endian.f32(&chunk[8..12])?;
                let alon = endian.f32(&chunk[12..16])?;
                if !dlat.is_finite() || !dlon.is_finite() || !alat.is_finite() || !alon.is_finite()
                {
                    return Err("Non-finite shift node in NTv2 sub-grid.".into());
                }
                nodes.push([dlat, dlon, alat, alon]);
            }
            cursor = end;
            subgrids.push(Subgrid {
                name,
                parent,
                s_lat_sec,
                n_lat_sec,
                e_long_west_sec,
                w_long_west_sec,
                lat_inc_sec,
                long_inc_sec,
                cols,
                rows,
                nodes,
            });
        }

        Ok(Self {
            sha256: actual,
            system_from,
            system_to,
            subgrids,
        })
    }

    fn select_subgrid(&self, lat_sec: f64, west_lon_sec: f64) -> Result<&Subgrid, String> {
        let mut candidates: Vec<&Subgrid> = self
            .subgrids
            .iter()
            .filter(|grid| grid.contains(lat_sec, west_lon_sec))
            .collect();
        if candidates.is_empty() {
            return Err("Coordinate lies outside the NTv2 grid coverage.".into());
        }
        // Prefer child sub-grids (non-NONE parent) and finest grid cell spacing.
        candidates.sort_by(|a, b| {
            let a_child = a.parent != "NONE" && !a.parent.is_empty();
            let b_child = b.parent != "NONE" && !b.parent.is_empty();
            b_child.cmp(&a_child).then_with(|| {
                (a.lat_inc_sec * a.long_inc_sec).total_cmp(&(b.lat_inc_sec * b.long_inc_sec))
            })
        });
        Ok(candidates[0])
    }

    /// Forward NTv2 shift (source datum -> target datum).
    /// NTv2 stores positive-west longitude shifts in arcseconds:
    /// `lat_out = lat_in + d_lat/3600`, `lon_west_out = lon_west_in + d_lon_west/3600`
    /// so east-positive longitude is `lon_out = lon_in - d_lon_west/3600`.
    pub(crate) fn forward(&self, lat_deg: f64, lon_deg: f64) -> Result<Ntv2ShiftResult, String> {
        let lat_sec = lat_deg * ARCSEC_PER_DEG;
        let west_lon_sec = -lon_deg * ARCSEC_PER_DEG;
        let sub = self.select_subgrid(lat_sec, west_lon_sec)?;
        let [dlat, dlon_west, alat, alon] = sub.interpolate(lat_sec, west_lon_sec)?;
        Ok(Ntv2ShiftResult {
            latitude_deg: (lat_sec + dlat) / ARCSEC_PER_DEG,
            longitude_deg: -(west_lon_sec + dlon_west) / ARCSEC_PER_DEG,
            subgrid: sub.name.clone(),
            lat_accuracy_arcsec: alat,
            lon_accuracy_arcsec: alon,
        })
    }

    /// Inverse NTv2 shift (target datum -> source datum) via fixed-point iteration.
    pub(crate) fn inverse(&self, lat_deg: f64, lon_deg: f64) -> Result<Ntv2ShiftResult, String> {
        let target_lat_sec = lat_deg * ARCSEC_PER_DEG;
        let target_west_sec = -lon_deg * ARCSEC_PER_DEG;
        let mut lat_sec = target_lat_sec;
        let mut west_sec = target_west_sec;
        for _ in 0..16 {
            let sub = self.select_subgrid(lat_sec, west_sec)?;
            let [dlat, dlon_west, alat, alon] = sub.interpolate(lat_sec, west_sec)?;
            let next_lat = target_lat_sec - dlat;
            let next_west = target_west_sec - dlon_west;
            if (next_lat - lat_sec).abs().max((next_west - west_sec).abs()) < 1e-8 {
                return Ok(Ntv2ShiftResult {
                    latitude_deg: next_lat / ARCSEC_PER_DEG,
                    longitude_deg: -next_west / ARCSEC_PER_DEG,
                    subgrid: sub.name.clone(),
                    lat_accuracy_arcsec: alat,
                    lon_accuracy_arcsec: alon,
                });
            }
            lat_sec = next_lat;
            west_sec = next_west;
        }
        Err("NTv2 inverse shift failed to converge.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_rec(buf: &mut Vec<u8>, key: &str, val: &[u8; 8]) {
        let mut k = [b' '; 8];
        let bytes = key.as_bytes();
        k[..bytes.len().min(8)].copy_from_slice(&bytes[..bytes.len().min(8)]);
        buf.extend_from_slice(&k);
        buf.extend_from_slice(val);
    }

    fn u32_val(v: u32, big: bool) -> [u8; 8] {
        let mut out = [0u8; 8];
        let b = if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        out[..4].copy_from_slice(&b);
        out
    }

    fn f64_val(v: f64, big: bool) -> [u8; 8] {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }

    fn str_val(s: &str) -> [u8; 8] {
        let mut out = [b' '; 8];
        let b = s.as_bytes();
        out[..b.len().min(8)].copy_from_slice(&b[..b.len().min(8)]);
        out
    }

    fn build_synthetic_gsb(big: bool) -> Vec<u8> {
        let mut buf = Vec::new();
        // Overview header (11 records)
        put_rec(&mut buf, "NUM_OREC", &u32_val(11, big));
        put_rec(&mut buf, "NUM_SREC", &u32_val(11, big));
        put_rec(&mut buf, "NUM_FILE", &u32_val(2, big));
        put_rec(&mut buf, "GS_TYPE", &str_val("SECONDS"));
        put_rec(&mut buf, "VERSION", &str_val("NTv2.0"));
        put_rec(&mut buf, "SYSTEM_F", &str_val("NAD27"));
        put_rec(&mut buf, "SYSTEM_T", &str_val("NAD83"));
        put_rec(&mut buf, "MAJOR_F", &f64_val(6378206.4, big));
        put_rec(&mut buf, "MINOR_F", &f64_val(6356583.8, big));
        put_rec(&mut buf, "MAJOR_T", &f64_val(6378137.0, big));
        put_rec(&mut buf, "MINOR_T", &f64_val(6356752.31414, big));

        // Parent grid: lat [40°, 42°] -> [144000, 151200], west lon [70°, 72°] -> [252000, 259200]
        // 2x2 grid (inc = 7200)
        put_rec(&mut buf, "SUB_NAME", &str_val("PARENT0"));
        put_rec(&mut buf, "PARENT", &str_val("NONE"));
        put_rec(&mut buf, "CREATED", &str_val("20261203"));
        put_rec(&mut buf, "UPDATED", &str_val("20261203"));
        put_rec(&mut buf, "S_LAT", &f64_val(144000.0, big));
        put_rec(&mut buf, "N_LAT", &f64_val(151200.0, big));
        put_rec(&mut buf, "E_LONG", &f64_val(252000.0, big));
        put_rec(&mut buf, "W_LONG", &f64_val(259200.0, big));
        put_rec(&mut buf, "LAT_INC", &f64_val(7200.0, big));
        put_rec(&mut buf, "LONG_INC", &f64_val(7200.0, big));
        put_rec(&mut buf, "GS_COUNT", &u32_val(4, big));
        for _ in 0..4 {
            for v in [0.5_f32, -1.0_f32, 0.2_f32, 0.3_f32] {
                buf.extend_from_slice(&if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                });
            }
        }

        // Child grid inside [40.5°, 41.5°] = [145800, 149400], west lon [70.5°, 71.5°] = [253800, 257400]
        put_rec(&mut buf, "SUB_NAME", &str_val("CHILD0"));
        put_rec(&mut buf, "PARENT", &str_val("PARENT0"));
        put_rec(&mut buf, "CREATED", &str_val("20261203"));
        put_rec(&mut buf, "UPDATED", &str_val("20261203"));
        put_rec(&mut buf, "S_LAT", &f64_val(145800.0, big));
        put_rec(&mut buf, "N_LAT", &f64_val(149400.0, big));
        put_rec(&mut buf, "E_LONG", &f64_val(253800.0, big));
        put_rec(&mut buf, "W_LONG", &f64_val(257400.0, big));
        put_rec(&mut buf, "LAT_INC", &f64_val(3600.0, big));
        put_rec(&mut buf, "LONG_INC", &f64_val(3600.0, big));
        put_rec(&mut buf, "GS_COUNT", &u32_val(4, big));
        let child_nodes = [
            [1.0_f32, -2.0, 0.05, 0.06],
            [1.2, -2.2, 0.05, 0.06],
            [1.4, -2.4, 0.05, 0.06],
            [1.6, -2.6, 0.05, 0.06],
        ];
        for node in child_nodes {
            for v in node {
                buf.extend_from_slice(&if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                });
            }
        }
        buf
    }

    #[test]
    fn parses_le_and_be_ntv2_selects_child_and_roundtrips() {
        for big in [false, true] {
            let bytes = build_synthetic_gsb(big);
            let digest = sha256_hex(&bytes);
            assert!(Ntv2Grid::from_bytes(&bytes, "0000").is_err());

            let grid = Ntv2Grid::from_bytes(&bytes, &digest).unwrap();
            assert_eq!(grid.system_from, "NAD27");
            assert_eq!(grid.system_to, "NAD83");

            // Point inside child sub-grid center: lat 41.0° N, lon -71.0° E (+71° W)
            let fwd = grid.forward(41.0, -71.0).unwrap();
            assert_eq!(fwd.subgrid, "CHILD0");
            // Mean of [1.0, 1.2, 1.4, 1.6] = 1.3 arcsec, mean of [-2.0, -2.2, -2.4, -2.6] = -2.3 west arcsec
            assert!((fwd.latitude_deg - (41.0 + 1.3 / 3600.0)).abs() < 1e-10);
            assert!((fwd.longitude_deg - (-71.0 + 2.3 / 3600.0)).abs() < 1e-10);

            let inv = grid.inverse(fwd.latitude_deg, fwd.longitude_deg).unwrap();
            assert!((inv.latitude_deg - 41.0).abs() < 1e-8);
            assert!((inv.longitude_deg + 71.0).abs() < 1e-8);

            // Point outside child, inside parent: 40.1° N, -70.1° E
            let parent_fwd = grid.forward(40.1, -70.1).unwrap();
            assert_eq!(parent_fwd.subgrid, "PARENT0");
        }
    }
}
