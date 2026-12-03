//! Stable, radiogenic (Sr-Nd-Pb, York isochron), and cosmogenic (10Be/26Al) isotope systems.

mod cosmogenic;
mod radiogenic;
mod stable;

pub(crate) use cosmogenic::{analyze_cosmogenic, cosmogenic_needs_packs};
pub(crate) use radiogenic::{analyze_radiogenic, run_york_isochron};
pub(crate) use stable::analyze_stable;

pub(crate) const STABLE_FORMAT: &str = "palikoi-stable-isotopes/1";
pub(crate) const RADIOGENIC_FORMAT: &str = "palikoi-radiogenic-isotopes/1";
pub(crate) const ISOCHRON_FORMAT: &str = "palikoi-york-isochron/1";
pub(crate) const COSMOGENIC_FORMAT: &str = "palikoi-cosmogenic-exposure/1";

pub(super) fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn padded_range(values: impl Iterator<Item = f64>, default: (f64, f64)) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return default;
    }
    if (hi - lo).abs() <= 1e-12 {
        let pad = hi.abs().max(1.0) * 0.1;
        (lo - pad, hi + pad)
    } else {
        let pad = (hi - lo) * 0.08;
        (lo - pad, hi + pad)
    }
}

pub(super) fn bisect(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    let f_lo = f(lo);
    for _ in 0..96 {
        let mid = 0.5 * (lo + hi);
        if mid == lo || mid == hi {
            return mid;
        }
        let val = f(mid);
        if val == 0.0 {
            return mid;
        }
        if (val > 0.0) == (f_lo > 0.0) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}
