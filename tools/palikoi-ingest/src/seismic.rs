//! Bounded seismic & geophysical waveform extractors: MiniSEED, SAC, and SEG-Y (rev 0/1).

use crate::{Result, digest, receipt, source};
use serde_json::{Value, json};
use std::path::Path;

const MAX_LIMIT: usize = 200_000;
const SAC_SENTINEL_F32: f32 = -12345.0;
const SAC_SENTINEL_I32: i32 = -12345;

// Full IBM037 EBCDIC -> ASCII mapping table (0x00..=0xFF)
const EBCDIC_TO_ASCII: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x9C, 0x09, 0x86, 0x7F, 0x97, 0x8D, 0x8E, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x9D, 0x85, 0x08, 0x87, 0x18, 0x19, 0x92, 0x8F, 0x1C, 0x1D, 0x1E, 0x1F,
    0x80, 0x81, 0x82, 0x83, 0x84, 0x0A, 0x17, 0x1B, 0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x05, 0x06, 0x07,
    0x90, 0x91, 0x16, 0x93, 0x94, 0x95, 0x96, 0x04, 0x98, 0x99, 0x9A, 0x9B, 0x14, 0x15, 0x9E, 0x1A,
    0x20, 0xA0, 0xE2, 0xE4, 0xE0, 0xE1, 0xE3, 0xE5, 0xE7, 0xF1, 0xA2, 0x2E, 0x3C, 0x28, 0x2B, 0x7C,
    0x26, 0xE9, 0xEA, 0xEB, 0xE8, 0xED, 0xEE, 0xEF, 0xEC, 0xDF, 0x21, 0x24, 0x2A, 0x29, 0x3B, 0xAC,
    0x2D, 0x2F, 0xC2, 0xC4, 0xC0, 0xC1, 0xC3, 0xC5, 0xC7, 0xD1, 0xA6, 0x2C, 0x25, 0x5F, 0x3E, 0x3F,
    0xF8, 0xC9, 0xCA, 0xCB, 0xC8, 0xCD, 0xCE, 0xCF, 0xCC, 0x60, 0x3A, 0x23, 0x40, 0x27, 0x3D, 0x22,
    0xD8, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0xAB, 0xBB, 0xF0, 0xFD, 0xFE, 0xB1,
    0xB0, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72, 0xAA, 0xBA, 0xE6, 0xB8, 0xC6, 0xA4,
    0xB5, 0x7E, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0xA1, 0xBF, 0xD0, 0xDD, 0xDE, 0xAE,
    0x5E, 0xA3, 0xA5, 0xB7, 0xA9, 0xA7, 0xB6, 0xBC, 0xBD, 0xBE, 0x5B, 0x5D, 0xAF, 0xA8, 0xB4, 0xD7,
    0x7B, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0xAD, 0xF4, 0xF6, 0xF2, 0xF3, 0xF5,
    0x7D, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0xB9, 0xFB, 0xFC, 0xF9, 0xFA, 0xFF,
    0x5C, 0xF7, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0xB2, 0xD4, 0xD6, 0xD2, 0xD3, 0xD5,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0xB3, 0xDB, 0xDC, 0xD9, 0xDA, 0x9F,
];

fn u16_end(b: &[u8], be: bool) -> u16 {
    let arr = [b[0], b[1]];
    if be {
        u16::from_be_bytes(arr)
    } else {
        u16::from_le_bytes(arr)
    }
}

fn i16_end(b: &[u8], be: bool) -> i16 {
    u16_end(b, be) as i16
}

fn u32_end(b: &[u8], be: bool) -> u32 {
    let arr = [b[0], b[1], b[2], b[3]];
    if be {
        u32::from_be_bytes(arr)
    } else {
        u32::from_le_bytes(arr)
    }
}

fn i32_end(b: &[u8], be: bool) -> i32 {
    u32_end(b, be) as i32
}

fn f32_end(b: &[u8], be: bool) -> f32 {
    f32::from_bits(u32_end(b, be))
}

fn f64_end(b: &[u8], be: bool) -> f64 {
    let arr = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
    if be {
        f64::from_be_bytes(arr)
    } else {
        f64::from_le_bytes(arr)
    }
}

fn ascii_field(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim().to_owned()
}

fn summarize(samples: &[f64]) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
    if samples.is_empty() {
        return (None, None, None, None);
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut sum = 0.0;
    let mut sq = 0.0;
    let mut count = 0usize;
    for &v in samples {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v;
            sq += v * v;
            count += 1;
        }
    }
    if count == 0 {
        return (None, None, None, None);
    }
    let n = count as f64;
    (Some(lo), Some(hi), Some(sum / n), Some((sq / n).sqrt()))
}

fn bounded_limit(limit: usize) -> Result<usize> {
    if limit == 0 || limit > MAX_LIMIT {
        return Err(format!("Provide a positive limit of at most {MAX_LIMIT}.").into());
    }
    Ok(limit)
}

fn seed_sample_rate(factor: i16, mult: i16) -> f64 {
    if factor > 0 && mult > 0 {
        f64::from(factor) * f64::from(mult)
    } else if factor > 0 && mult < 0 {
        -f64::from(factor) / f64::from(mult)
    } else if factor < 0 && mult > 0 {
        -f64::from(mult) / f64::from(factor)
    } else if factor < 0 && mult < 0 {
        1.0 / (f64::from(-factor) * f64::from(-mult))
    } else {
        0.0
    }
}

fn sign_extend(val: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((val << shift) as i32) >> shift
}

fn decode_steim(payload: &[u8], expected: usize, be: bool, is_steim2: bool) -> Result<Vec<f64>> {
    let n_frames = payload.len() / 64;
    let mut out = Vec::with_capacity(expected);
    if n_frames == 0 || expected == 0 {
        return Ok(out);
    }
    // Frame 0 word 1 is x0 (forward integration constant)
    let mut prev: i32 = 0;
    let mut first_sample_seen = false;
    for f in 0..n_frames {
        let frame = &payload[f * 64..(f + 1) * 64];
        let ctrl = u32_end(&frame[0..4], be);
        let start_word = if f == 0 {
            let x0 = i32_end(&frame[4..8], be);
            prev = x0;
            // For f == 0, words 1 and 2 are x0 and xn; word 3 starts differences
            3
        } else {
            1
        };
        for w in start_word..16 {
            if out.len() >= expected {
                return Ok(out);
            }
            let nibble = (ctrl >> (30 - 2 * w)) & 0x3;
            let word = u32_end(&frame[w * 4..(w + 1) * 4], be);
            match nibble {
                0 => {}
                1 => {
                    // 4 x 8-bit signed diffs
                    for k in 0..4 {
                        if out.len() >= expected {
                            break;
                        }
                        let byte = ((word >> (24 - 8 * k)) & 0xFF) as i8 as i32;
                        let val = if !first_sample_seen {
                            first_sample_seen = true;
                            prev
                        } else {
                            prev.wrapping_add(byte)
                        };
                        prev = val;
                        out.push(f64::from(val));
                    }
                }
                2 => {
                    if !is_steim2 {
                        // Steim-1: 2 x 16-bit signed diffs
                        for k in 0..2 {
                            if out.len() >= expected {
                                break;
                            }
                            let diff = ((word >> (16 - 16 * k)) & 0xFFFF) as i16 as i32;
                            let val = if !first_sample_seen {
                                first_sample_seen = true;
                                prev
                            } else {
                                prev.wrapping_add(diff)
                            };
                            prev = val;
                            out.push(f64::from(val));
                        }
                    } else {
                        let dnib = (word >> 30) & 0x3;
                        let (count, bits) = match dnib {
                            1 => (1usize, 30u32),
                            2 => (2, 15),
                            3 => (3, 10),
                            _ => return Err("Invalid Steim-2 nibble=2 dnib=0.".into()),
                        };
                        for k in 0..count {
                            if out.len() >= expected {
                                break;
                            }
                            let shift = (count - 1 - k) as u32 * bits;
                            let mask = (1u32 << bits) - 1;
                            let diff = sign_extend((word >> shift) & mask, bits);
                            let val = if !first_sample_seen {
                                first_sample_seen = true;
                                prev
                            } else {
                                prev.wrapping_add(diff)
                            };
                            prev = val;
                            out.push(f64::from(val));
                        }
                    }
                }
                3 => {
                    if !is_steim2 {
                        // Steim-1: 1 x 32-bit signed diff
                        let diff = word as i32;
                        let val = if !first_sample_seen {
                            first_sample_seen = true;
                            prev
                        } else {
                            prev.wrapping_add(diff)
                        };
                        prev = val;
                        out.push(f64::from(val));
                    } else {
                        let dnib = (word >> 30) & 0x3;
                        let (count, bits) = match dnib {
                            0 => (5usize, 6u32),
                            1 => (6, 5),
                            2 => (7, 4),
                            _ => return Err("Invalid Steim-2 nibble=3 dnib=3.".into()),
                        };
                        for k in 0..count {
                            if out.len() >= expected {
                                break;
                            }
                            let shift = (count - 1 - k) as u32 * bits;
                            let mask = (1u32 << bits) - 1;
                            let diff = sign_extend((word >> shift) & mask, bits);
                            let val = if !first_sample_seen {
                                first_sample_seen = true;
                                prev
                            } else {
                                prev.wrapping_add(diff)
                            };
                            prev = val;
                            out.push(f64::from(val));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

pub(crate) fn extract_miniseed(path: &Path, limit: usize) -> Result<Value> {
    let limit = bounded_limit(limit)?;
    let bytes = source(path)?;
    if bytes.len() < 48 {
        return Err("MiniSEED file shorter than 48-byte SEED header.".into());
    }
    let sha = digest(&bytes);

    let mut pos = 0usize;
    let mut meta: Option<(String, String, String, String, String, f64, &'static str)> = None;
    let mut all_samples: Vec<f64> = Vec::new();
    let mut total_samples: usize = 0;
    let mut record_count: usize = 0;

    while pos + 48 <= bytes.len() {
        let rec = &bytes[pos..];
        // Detect header endianness from BTIME year plausibility
        let year_be = u16::from_be_bytes([rec[20], rec[21]]);
        let year_le = u16::from_le_bytes([rec[20], rec[21]]);
        let hdr_be = if (1900..=2150).contains(&year_be) {
            true
        } else if (1900..=2150).contains(&year_le) {
            false
        } else {
            return Err("Unrecognized MiniSEED BTIME year in fixed header.".into());
        };

        let station = ascii_field(&rec[8..13]);
        let location = ascii_field(&rec[13..15]);
        let channel = ascii_field(&rec[15..18]);
        let network = ascii_field(&rec[18..20]);
        let year = u16_end(&rec[20..22], hdr_be);
        let jday = u16_end(&rec[22..24], hdr_be);
        let hour = rec[24];
        let min = rec[25];
        let sec = rec[26];
        let frac = u16_end(&rec[28..30], hdr_be);
        let n_samples = usize::from(u16_end(&rec[30..32], hdr_be));
        let sr_factor = i16_end(&rec[32..34], hdr_be);
        let sr_mult = i16_end(&rec[34..36], hdr_be);
        let n_blockettes = rec[39];
        let data_offset = usize::from(u16_end(&rec[44..46], hdr_be));
        let mut blk_off = usize::from(u16_end(&rec[46..48], hdr_be));

        let mut encoding = 4u8;
        let mut data_be = hdr_be;
        let mut rec_len = 512usize;
        for _ in 0..n_blockettes {
            if blk_off == 0 || blk_off + 8 > rec.len() {
                break;
            }
            let blk_type = u16_end(&rec[blk_off..blk_off + 2], hdr_be);
            let next_blk = usize::from(u16_end(&rec[blk_off + 2..blk_off + 4], hdr_be));
            if blk_type == 1000 && blk_off + 8 <= rec.len() {
                encoding = rec[blk_off + 4];
                data_be = rec[blk_off + 5] != 0;
                let exp_len = rec[blk_off + 6];
                if (8..=20).contains(&exp_len) {
                    rec_len = 1usize << exp_len;
                }
            }
            blk_off = next_blk;
        }

        let record_end = (pos + rec_len).min(bytes.len());
        if data_offset > record_end - pos {
            return Err("MiniSEED data_offset exceeds record length.".into());
        }
        let payload = &bytes[pos + data_offset..record_end];
        let enc_label = match encoding {
            1 => "int16",
            3 => "int32",
            4 => "ieee-float32",
            5 => "ieee-float64",
            10 => "steim1",
            11 => "steim2",
            _ => {
                return Err(
                    format!("Unsupported MiniSEED Blockette 1000 encoding {encoding}.").into(),
                );
            }
        };

        if meta.is_none() {
            let start = format!("{year:04}-{jday:03}T{hour:02}:{min:02}:{sec:02}.{frac:04}");
            meta = Some((
                station,
                network,
                location,
                channel,
                start,
                seed_sample_rate(sr_factor, sr_mult),
                enc_label,
            ));
        }

        total_samples += n_samples;
        record_count += 1;

        let remaining = limit.saturating_sub(all_samples.len());
        if remaining > 0 && n_samples > 0 {
            let want = n_samples.min(remaining);
            match encoding {
                1 => {
                    for chunk in payload.as_chunks::<2>().0.iter().take(want) {
                        all_samples.push(f64::from(i16_end(chunk, data_be)));
                    }
                }
                3 => {
                    for chunk in payload.as_chunks::<4>().0.iter().take(want) {
                        all_samples.push(f64::from(i32_end(chunk, data_be)));
                    }
                }
                4 => {
                    for chunk in payload.as_chunks::<4>().0.iter().take(want) {
                        all_samples.push(f64::from(f32_end(chunk, data_be)));
                    }
                }
                5 => {
                    for chunk in payload.as_chunks::<8>().0.iter().take(want) {
                        all_samples.push(f64_end(chunk, data_be));
                    }
                }
                10 => {
                    all_samples.extend(decode_steim(payload, want, data_be, false)?);
                }
                11 => {
                    all_samples.extend(decode_steim(payload, want, data_be, true)?);
                }
                _ => unreachable!(),
            }
        }
        pos += rec_len;
    }

    let (station, network, location, channel, start_time, sr, encoding) =
        meta.ok_or("No valid MiniSEED records found.")?;
    let (s_min, s_max, s_mean, s_rms) = summarize(&all_samples);
    let data = json!({
        "format_kind": "miniseed",
        "station": station,
        "network": network,
        "location": location,
        "channel": channel,
        "start_time_utc": start_time,
        "sampling_rate_hz": sr,
        "dt_s": if sr > 0.0 { Some(1.0 / sr) } else { None },
        "encoding": encoding,
        "record_count": record_count,
        "total_samples": total_samples,
        "returned_samples": all_samples.len(),
        "truncated": total_samples > all_samples.len(),
        "stats": {
            "min": s_min,
            "max": s_max,
            "mean": s_mean,
            "rms": s_rms,
        },
        "samples": all_samples,
    });
    receipt("miniseed-read/v1", &sha, data)
}

pub(crate) fn extract_sac(path: &Path, limit: usize) -> Result<Value> {
    let limit = bounded_limit(limit)?;
    let bytes = source(path)?;
    if bytes.len() < 632 {
        return Err("SAC file shorter than mandatory 632-byte binary header.".into());
    }
    let sha = digest(&bytes);

    // Header field i32[6] (offset 280 + 6*4 = 304) is NVHDR (standard == 6)
    let nvhdr_le = i32_end(&bytes[304..308], false);
    let nvhdr_be = i32_end(&bytes[304..308], true);
    let be = if nvhdr_le == 6 {
        false
    } else if nvhdr_be == 6 {
        true
    } else {
        return Err("Unrecognized SAC header (NVHDR != 6 in both byte orders).".into());
    };

    let read_f = |idx: usize| -> Option<f64> {
        let off = idx * 4;
        let v = f32_end(&bytes[off..off + 4], be);
        if (v - SAC_SENTINEL_F32).abs() < 1e-2 || !v.is_finite() {
            None
        } else {
            Some(f64::from(v))
        }
    };
    let read_i = |idx: usize| -> Option<i32> {
        let off = 280 + idx * 4;
        let v = i32_end(&bytes[off..off + 4], be);
        (v != SAC_SENTINEL_I32).then_some(v)
    };
    let read_k = |off: usize, len: usize| -> Option<String> {
        let s = ascii_field(&bytes[off..off + len]);
        (!s.is_empty() && !s.starts_with("-12345")).then_some(s)
    };

    let npts_raw = read_i(9).ok_or("SAC header missing NPTS.")?;
    if npts_raw < 0 {
        return Err("Negative NPTS in SAC header.".into());
    }
    let npts = npts_raw as usize;
    let payload = &bytes[632..];
    if payload.len() < npts.saturating_mul(4) {
        return Err("Truncated SAC waveform payload relative to NPTS.".into());
    }

    let take_n = npts.min(limit);
    let mut samples = Vec::with_capacity(take_n);
    for chunk in payload.as_chunks::<4>().0.iter().take(take_n) {
        samples.push(f64::from(f32_end(chunk, be)));
    }
    let (s_min, s_max, s_mean, s_rms) = summarize(&samples);

    let data = json!({
        "format_kind": "sac",
        "byte_order": if be { "big-endian" } else { "little-endian" },
        "dt_s": read_f(0),
        "b_s": read_f(5),
        "e_s": read_f(6),
        "stla": read_f(31),
        "stlo": read_f(32),
        "stel_m": read_f(33),
        "evla": read_f(35),
        "evlo": read_f(36),
        "evdp_km": read_f(38),
        "dist_km": read_f(50),
        "az_deg": read_f(51),
        "baz_deg": read_f(52),
        "station": read_k(440, 8),
        "channel": read_k(600, 8),
        "network": read_k(608, 8),
        "location": read_k(456, 8),
        "total_samples": npts,
        "returned_samples": samples.len(),
        "truncated": npts > samples.len(),
        "stats": {
            "min": s_min,
            "max": s_max,
            "mean": s_mean,
            "rms": s_rms,
        },
        "samples": samples,
    });
    receipt("sac-read/v1", &sha, data)
}

fn decode_ibm_float(bits: u32) -> f64 {
    if bits == 0 {
        return 0.0;
    }
    let sign = if (bits >> 31) != 0 { -1.0 } else { 1.0 };
    let exp_ibm = ((bits >> 24) & 0x7F) as i32 - 64;
    let frac = f64::from(bits & 0x00FF_FFFF) / 16_777_216.0;
    if frac == 0.0 {
        return 0.0;
    }
    sign * frac * 16.0_f64.powi(exp_ibm)
}

fn decode_textual_reel(hdr: &[u8]) -> (String, &'static str) {
    let ebcdic_hits = hdr.iter().filter(|&&b| b == 0x40 || b == 0xC3).count();
    let ascii_hits = hdr.iter().filter(|&&b| b == b' ').count();
    if ebcdic_hits > ascii_hits {
        let converted: Vec<u8> = hdr
            .iter()
            .map(|&b| EBCDIC_TO_ASCII[usize::from(b)])
            .collect();
        (
            String::from_utf8_lossy(&converted).trim().to_owned(),
            "ebcdic",
        )
    } else {
        (String::from_utf8_lossy(hdr).trim().to_owned(), "ascii")
    }
}

pub(crate) fn extract_segy(path: &Path, trace_limit: usize, sample_limit: usize) -> Result<Value> {
    if trace_limit == 0 || trace_limit > 2000 {
        return Err("Provide trace_limit between 1 and 2000.".into());
    }
    let sample_limit = bounded_limit(sample_limit)?;
    let bytes = source(path)?;
    if bytes.len() < 3600 {
        return Err("SEG-Y file shorter than 3600-byte reel + binary header.".into());
    }
    let sha = digest(&bytes);

    let (textual_header, text_encoding) = decode_textual_reel(&bytes[0..3200]);
    let bin = &bytes[3200..3600];
    let dt_us = i16_end(&bin[16..18], true);
    let ns_default = usize::from(u16_end(&bin[20..22], true));
    let fmt_code = i16_end(&bin[24..26], true);
    let rev_raw = u16_end(&bin[300..302], true);

    let sample_bytes = match fmt_code {
        1 | 2 | 5 => 4usize,
        3 => 2usize,
        8 => 1usize,
        _ => {
            return Err(format!("Unsupported SEG-Y sample data format code {fmt_code}.").into());
        }
    };

    let mut pos = 3600usize;
    let mut traces = Vec::new();
    let mut total_traces = 0usize;
    while pos + 240 <= bytes.len() {
        let tr_hdr = &bytes[pos..pos + 240];
        let trace_seq_line = i32_end(&tr_hdr[0..4], true);
        let cdp = i32_end(&tr_hdr[20..24], true);
        let offset_m = i32_end(&tr_hdr[36..40], true);
        let coord_scalar = i16_end(&tr_hdr[70..72], true);
        let scale = if coord_scalar > 0 {
            f64::from(coord_scalar)
        } else if coord_scalar < 0 {
            1.0 / f64::from(-coord_scalar)
        } else {
            1.0
        };
        let sx = f64::from(i32_end(&tr_hdr[72..76], true)) * scale;
        let sy = f64::from(i32_end(&tr_hdr[76..80], true)) * scale;
        let gx = f64::from(i32_end(&tr_hdr[80..84], true)) * scale;
        let gy = f64::from(i32_end(&tr_hdr[84..88], true)) * scale;
        let tr_ns = usize::from(u16_end(&tr_hdr[114..116], true));
        let ns = if tr_ns > 0 { tr_ns } else { ns_default };
        let tr_dt_us = i16_end(&tr_hdr[116..118], true);
        let eff_dt_us = if tr_dt_us > 0 { tr_dt_us } else { dt_us };

        pos += 240;
        let byte_len = ns.saturating_mul(sample_bytes);
        if pos + byte_len > bytes.len() {
            return Err("Truncated SEG-Y trace sample payload.".into());
        }
        let payload = &bytes[pos..pos + byte_len];
        pos += byte_len;
        total_traces += 1;

        if traces.len() < trace_limit {
            let take = ns.min(sample_limit);
            let mut vals = Vec::with_capacity(take);
            match fmt_code {
                1 => {
                    for c in payload.as_chunks::<4>().0.iter().take(take) {
                        vals.push(decode_ibm_float(u32_end(c, true)));
                    }
                }
                2 => {
                    for c in payload.as_chunks::<4>().0.iter().take(take) {
                        vals.push(f64::from(i32_end(c, true)));
                    }
                }
                3 => {
                    for c in payload.as_chunks::<2>().0.iter().take(take) {
                        vals.push(f64::from(i16_end(c, true)));
                    }
                }
                5 => {
                    for c in payload.as_chunks::<4>().0.iter().take(take) {
                        vals.push(f64::from(f32_end(c, true)));
                    }
                }
                8 => {
                    for &b in payload.iter().take(take) {
                        vals.push(f64::from(b as i8));
                    }
                }
                _ => unreachable!(),
            }
            let (tmin, tmax, tmean, trms) = summarize(&vals);
            traces.push(json!({
                "trace_seq_line": trace_seq_line,
                "cdp": cdp,
                "offset_m": offset_m,
                "source_x": sx,
                "source_y": sy,
                "group_x": gx,
                "group_y": gy,
                "dt_s": f64::from(eff_dt_us) * 1e-6,
                "sample_count": ns,
                "returned_samples": vals.len(),
                "stats": {"min": tmin, "max": tmax, "mean": tmean, "rms": trms},
                "samples": vals,
            }));
        }
    }

    let preview: String = textual_header.chars().take(400).collect();
    let data = json!({
        "format_kind": "segy",
        "text_encoding": text_encoding,
        "textual_header_preview": preview,
        "sample_interval_us": dt_us,
        "dt_s": f64::from(dt_us) * 1e-6,
        "samples_per_trace": ns_default,
        "format_code": fmt_code,
        "segy_revision_raw": rev_raw,
        "total_traces": total_traces,
        "returned_traces": traces.len(),
        "truncated_traces": total_traces > traces.len(),
        "traces": traces,
    });
    receipt("segy-read/v1", &sha, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extracts_miniseed_sac_and_segy_with_provenance() {
        let dir = std::env::temp_dir().join(format!("palikoi-seismic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. MiniSEED IEEE f32 BE 512-byte record
        let mut mseed = vec![0u8; 512];
        mseed[0..6].copy_from_slice(b"000001");
        mseed[6] = b'D';
        mseed[7] = b' ';
        mseed[8..13].copy_from_slice(b"TEST ");
        mseed[13..15].copy_from_slice(b"00");
        mseed[15..18].copy_from_slice(b"BHZ");
        mseed[18..20].copy_from_slice(b"XX");
        mseed[20..22].copy_from_slice(&2024u16.to_be_bytes());
        mseed[22..24].copy_from_slice(&120u16.to_be_bytes());
        mseed[30..32].copy_from_slice(&4u16.to_be_bytes());
        mseed[32..34].copy_from_slice(&40i16.to_be_bytes());
        mseed[34..36].copy_from_slice(&1i16.to_be_bytes());
        mseed[39] = 1; // 1 blockette
        mseed[44..46].copy_from_slice(&64u16.to_be_bytes());
        mseed[46..48].copy_from_slice(&48u16.to_be_bytes());
        // Blockette 1000 at 48
        mseed[48..50].copy_from_slice(&1000u16.to_be_bytes());
        mseed[52] = 4; // IEEE float32
        mseed[53] = 1; // big-endian
        mseed[54] = 9; // 2^9 = 512 bytes
        for (k, v) in [1.25_f32, -2.5, 3.75, 0.5].iter().enumerate() {
            mseed[64 + k * 4..64 + (k + 1) * 4].copy_from_slice(&v.to_be_bytes());
        }
        let mseed_path = dir.join("test.mseed");
        std::fs::File::create(&mseed_path)
            .unwrap()
            .write_all(&mseed)
            .unwrap();
        let ms_out = extract_miniseed(&mseed_path, 100).unwrap();
        assert_eq!(ms_out["format"], "palikoi-external-data-extract/1");
        assert_eq!(ms_out["data"]["station"], "TEST");
        assert_eq!(ms_out["data"]["sampling_rate_hz"], 40.0);
        assert_eq!(ms_out["data"]["samples"], json!([1.25, -2.5, 3.75, 0.5]));

        // 2. SAC LE with sentinel -12345 and 3 samples
        let mut sac = vec![0u8; 632 + 12];
        for i in 0..70 {
            sac[i * 4..(i + 1) * 4].copy_from_slice(&(-12345.0_f32).to_le_bytes());
        }
        for i in 0..40 {
            sac[280 + i * 4..280 + (i + 1) * 4].copy_from_slice(&(-12345_i32).to_le_bytes());
        }
        sac[0..4].copy_from_slice(&0.02_f32.to_le_bytes()); // DELTA
        sac[31 * 4..32 * 4].copy_from_slice(&35.5_f32.to_le_bytes()); // STLA
        sac[280 + 6 * 4..280 + 7 * 4].copy_from_slice(&6_i32.to_le_bytes()); // NVHDR=6
        sac[280 + 9 * 4..280 + 10 * 4].copy_from_slice(&3_i32.to_le_bytes()); // NPTS=3
        sac[440..448].copy_from_slice(b"ST01    ");
        for (k, v) in [10.0_f32, 20.0, -5.0].iter().enumerate() {
            sac[632 + k * 4..632 + (k + 1) * 4].copy_from_slice(&v.to_le_bytes());
        }
        let sac_path = dir.join("test.sac");
        std::fs::File::create(&sac_path)
            .unwrap()
            .write_all(&sac)
            .unwrap();
        let sac_out = extract_sac(&sac_path, 100).unwrap();
        assert_eq!(sac_out["data"]["station"], "ST01");
        assert!(sac_out["data"]["evla"].is_null());
        assert_eq!(sac_out["data"]["samples"], json!([10.0, 20.0, -5.0]));

        // 3. SEG-Y EBCDIC reel + binary header (IBM float format 1) + 1 trace (3 samples)
        let mut segy = vec![0x40u8; 3200]; // EBCDIC spaces
        segy[0] = 0xC3; // 'C'
        segy[1] = 0xF1; // '1'
        let mut bin = vec![0u8; 400];
        bin[16..18].copy_from_slice(&2000i16.to_be_bytes()); // 2000 us = 2 ms
        bin[20..22].copy_from_slice(&3u16.to_be_bytes());
        bin[24..26].copy_from_slice(&1i16.to_be_bytes()); // IBM float
        segy.extend_from_slice(&bin);
        let mut tr_hdr = vec![0u8; 240];
        tr_hdr[0..4].copy_from_slice(&1i32.to_be_bytes());
        tr_hdr[20..24].copy_from_slice(&105i32.to_be_bytes());
        segy.extend_from_slice(&tr_hdr);
        // IBM float values: +1.0 = 0x41100000, -0.5 = 0xC0800000, 0.0 = 0x00000000
        for bits in [0x4110_0000u32, 0xC080_0000u32, 0x0000_0000u32] {
            segy.extend_from_slice(&bits.to_be_bytes());
        }
        let segy_path = dir.join("test.sgy");
        std::fs::File::create(&segy_path)
            .unwrap()
            .write_all(&segy)
            .unwrap();
        let segy_out = extract_segy(&segy_path, 10, 100).unwrap();
        assert_eq!(segy_out["data"]["text_encoding"], "ebcdic");
        assert_eq!(segy_out["data"]["traces"][0]["cdp"], 105);
        assert_eq!(
            segy_out["data"]["traces"][0]["samples"],
            json!([1.0, -0.5, 0.0])
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
