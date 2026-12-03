//! Verify a user-prepared fixed-bulk table and its pressure–temperature axes.

use super::{ACEBUCHES_ID, HELD_OUT_ID};
use crate::experiment::{field, fields, label, list, number};
use crate::json::Value;
use crate::packs::sha256_hex;
use crate::whole_rock::{Axis, Grid};

const MAX_TABLE_BYTES: usize = 2 * 1024 * 1024;
const MAX_GRID_NODES: usize = 4096;
const LEGACY_FORMAT: &str = "palikoi-fixed-bulk-equilibrium-grid/2";
const FORMAT: &str = "palikoi-fixed-bulk-equilibrium-grid/3";
const AXES_MAGIC: &[u8] = b"PLKMB003\n";
const COMPONENTS: [&str; 11] = [
    "SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O",
];

pub(super) fn load(bulk: &str, input: &Value) -> Result<Grid, String> {
    fields(input, "local equilibrium grid", &["manifest", "table_hex"])?;
    let manifest = field(input, "manifest")?;
    let format = label(manifest, "format")?;
    if !matches!(format, FORMAT | LEGACY_FORMAT) {
        return Err(format!("Use a local {FORMAT} or {LEGACY_FORMAT} manifest."));
    }
    if matches!(bulk, ACEBUCHES_ID | HELD_OUT_ID) || label(manifest, "id")? != bulk {
        return Err("Provide a unique local bulk_reference matching the manifest ID.".into());
    }
    let assay = field(manifest, "assay")?;
    label(assay, "source")?;
    let assumptions = field(manifest, "assumptions")?;
    label(assumptions, "source")?;
    let ferric = number(assumptions, "ferric_fraction_of_total_iron")?;
    if !(0.0..=1.0).contains(&ferric)
        || number(assumptions, "water_g_added_to_reported_dry_oxide_basis")? < 0.0
    {
        return Err(
            "The local grid needs nonnegative added water and a ferric fraction in 0–1.".into(),
        );
    }
    let engine = field(manifest, "engine")?;
    if label(engine, "name")? != "MAGEMin"
        || label(engine, "version")? != "2.1.0"
        || label(engine, "database")? != "mb (tc_ds62)"
        || label(engine, "revision")? != "129845602aa559731b6b0146e4581bd0e75a2642"
        || label(engine, "model_choices")? != "Augitic clinopyroxene and standard ilmenite"
    {
        return Err(
            "Use the pinned MAGEMin 2.1.0 metabasite preparation sampler for a local grid.".into(),
        );
    }
    let components = list(
        field(engine, "components")?,
        "metabasite components",
        11,
        11,
    )?;
    if !components
        .iter()
        .map(Value::text)
        .eq(COMPONENTS.into_iter().map(Some))
    {
        return Err("The local grid uses an unsupported component order.".into());
    }
    let axes = field(manifest, "grid")?;
    let pressure = Axis::read(field(axes, "pressure_gpa")?)?;
    let temperature = Axis::read(field(axes, "temperature_c")?)?;
    if pressure.start <= 0.0 || temperature.start <= -273.15 {
        return Err(
            "Use positive pressure in GPa and temperature above absolute zero in °C.".into(),
        );
    }
    if pressure.count * temperature.count > MAX_GRID_NODES {
        return Err(format!(
            "Use at most {MAX_GRID_NODES} local equilibrium nodes."
        ));
    }
    let text = field(input, "table_hex")?
        .text()
        .ok_or("Provide the local equilibrium table as lowercase hexadecimal text.")?;
    let (pairs, remainder) = text.as_bytes().as_chunks::<2>();
    if pairs.is_empty() || pairs.len() > MAX_TABLE_BYTES || !remainder.is_empty() {
        return Err("Invalid hex-encoded local equilibrium table length.".into());
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err("Use lowercase hexadecimal for the local equilibrium table."),
    };
    let table = pairs
        .iter()
        .map(|&[a, b]| Ok(digit(a)? * 16 + digit(b)?))
        .collect::<Result<Vec<_>, &str>>()?;
    let claimed = label(manifest, "table_sha256")?;
    if claimed != sha256_hex(&table) {
        return Err("Local equilibrium table differs from the manifest SHA-256.".into());
    }
    let table = if format == FORMAT {
        let mut header = AXES_MAGIC.to_vec();
        for axis in [&pressure, &temperature] {
            header.extend_from_slice(&axis.start.to_le_bytes());
            header.extend_from_slice(&axis.step.to_le_bytes());
            header.extend_from_slice(&(axis.count as u32).to_le_bytes());
        }
        table
            .strip_prefix(header.as_slice())
            .ok_or("Local equilibrium axes differ from the coordinates pinned in the table.")?
    } else {
        if (pressure.start, pressure.step, pressure.count) != (0.55, 0.01, 11)
            || (temperature.start, temperature.step, temperature.count) != (780.0, 5.0, 35)
        {
            return Err("Edition 2 local tables use the original 0.55–0.65 GPa, 780–950 °C grid. Prepare custom axes using edition 3.".into());
        }
        table.as_slice()
    };
    if !table.starts_with(b"MTLPT002\n") {
        return Err("Use a metabasite equilibrium table with phase volumes.".into());
    }
    Grid::read(&manifest.encode(), table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_path_replays_a_self_contained_grid_and_rejects_digest_mismatch() {
        let mut bytes = AXES_MAGIC.to_vec();
        for (start, step, count) in [(0.7_f64, 0.02_f64, 2_u32), (760.0, 50.0, 3)] {
            bytes.extend_from_slice(&start.to_le_bytes());
            bytes.extend_from_slice(&step.to_le_bytes());
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        bytes.extend_from_slice(b"MTLPT002\n\x01\x03amp");
        let parts = [
            0.75_f32, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 400.0,
        ];
        let mut node = vec![0];
        node.extend(parts.into_iter().flat_map(f32::to_le_bytes));
        let node_count = 6;
        for index in 0..=node_count {
            bytes.extend_from_slice(&((index * node.len()) as u32).to_le_bytes());
        }
        bytes.extend(node.repeat(node_count));
        let hex = bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let input = |digest: &str| {
            let example = r#"{
                "format": "mantlume-metabasite-path/1",
                "bulk_reference": "synthetic-custom-bulk",
                "steps_per_segment": 1,
                "path": {"source": "Palikoi synthetic numerical control", "knots": [
                    {"name": "First", "elapsed_myr": 0, "pressure_gpa": 0.7, "temperature_c": 770},
                    {"name": "Last", "elapsed_myr": 1, "pressure_gpa": 0.72, "temperature_c": 860}
                ]},
                "local_equilibrium_grid": {"table_hex": "%TABLE%", "manifest": {
                    "id": "synthetic-custom-bulk", "format": "palikoi-fixed-bulk-equilibrium-grid/3",
                    "table_sha256": "%DIGEST%",
                    "assay": {"source": "Palikoi synthetic numerical control", "wt_percent": {
                        "SiO2": 75, "Al2O3": 25, "CaO": 0, "MgO": 0, "Fe2O3_total": 0,
                        "K2O": 0, "Na2O": 0, "TiO2": 0, "MnO": 0}},
                    "assumptions": {"source": "Palikoi synthetic numerical control",
                        "water_g_added_to_reported_dry_oxide_basis": 0, "ferric_fraction_of_total_iron": 0},
                    "engine": {"name": "MAGEMin", "version": "2.1.0", "database": "mb (tc_ds62)",
                        "revision": "129845602aa559731b6b0146e4581bd0e75a2642",
                        "model_choices": "Augitic clinopyroxene and standard ilmenite",
                        "components": ["SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O"]},
                    "grid": {"pressure_gpa": {"start": 0.7, "step": 0.02, "count": 2},
                        "temperature_c": {"start": 760, "step": 50, "count": 3}}
                }}
            }"#;
            crate::json::parse(&example.replace("%TABLE%", &hex).replace("%DIGEST%", digest))
                .unwrap()
        };
        let result = crate::metabasite::run(&input(&sha256_hex(&bytes)), &[]).unwrap();
        assert_eq!(
            label(&result, "model"),
            Ok("local-fixed-bulk-magemin-grid/v1")
        );
        let frames = list(field(&result, "frames").unwrap(), "frames", 2, 2).unwrap();
        assert_eq!(number(&frames[1], "melt_vol_percent"), Ok(0.0));
        assert_eq!(
            number(&frames[1], "max_bulk_balance_residual_wt_percent"),
            Ok(0.0)
        );
        let error = crate::metabasite::run(&input("tampered digest"), &[]).unwrap_err();
        assert!(error.contains("differs from the manifest SHA-256"));
        let shifted_grid = input(&sha256_hex(&bytes))
            .encode()
            .replace("\"start\":0.7", "\"start\":0.68");
        let error =
            crate::metabasite::run(&crate::json::parse(&shifted_grid).unwrap(), &[]).unwrap_err();
        assert!(error.contains("axes differ"), "{error}");
        let outside = input(&sha256_hex(&bytes))
            .encode()
            .replace("\"pressure_gpa\":0.72", "\"pressure_gpa\":0.73");
        let error =
            crate::metabasite::run(&crate::json::parse(&outside).unwrap(), &[]).unwrap_err();
        assert!(error.contains("outside this bulk grid"), "{error}");
    }
}
