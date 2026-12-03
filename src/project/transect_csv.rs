use super::reopen;
use crate::experiment::{field, label, number};
use crate::export::csv_text;
use crate::json::Value;
use crate::metapelite::coupled::{ENERGETIC_MODEL, RESULT_FORMAT};
use crate::packs::Pack;

const PROVENANCE_COLUMNS: &str = concat!(
    "format,project_title,body,sample_id,assay_pack,assay_pack_version,assay_layer,assay_feature_id,",
    "sample_latitude_deg,sample_longitude_east_deg,",
    "formation_pack,formation_pack_version,formation_layer,formation_feature_id,formation_unit_code,",
    "app_version,model,equilibrium_model,thermal_method,",
);
const TRAJECTORY_COLUMNS: &str = concat!(
    "elapsed_myr,age_ma,depth_km,vertical_velocity_km_myr,pressure_gpa,temperature_c,",
    "waypoint,equilibrium,phase_codes,",
    "retained_kg_per_initial_kg,cumulative_fluid_kg_per_initial_kg,cumulative_melt_kg_per_initial_kg,",
    "inventory_residual_kg_per_initial_kg,equilibrium_residual_wt_percent,",
    "step_index,bulk_before_extraction_kg_per_initial_kg",
);
const PHASE_COLUMNS: &str = concat!(
    "step_index,equilibrium,phase_code,phase_name,phase_volume_method,wt_percent_before_extraction,",
    "volume_cm3_per_100g_bulk_before_extraction,solid_vol_percent_before_extraction",
);
const ENERGY_COLUMNS: &str = concat!(
    ",sequestered_core_kg_per_initial_kg,conductive_j_m2,advective_j_m2,radiogenic_j_m2,",
    "reaction_j_m2,extracted_fluid_j_m2,extracted_melt_j_m2,column_storage_change_j_m2,",
    "residual_j_m2,residual_c_equivalent,parcel_temperature_after_source_c",
);
const ENERGY_FIELDS: [&str; 10] = [
    "conductive_j_m2",
    "advective_j_m2",
    "radiogenic_j_m2",
    "reaction_j_m2",
    "extracted_fluid_j_m2",
    "extracted_melt_j_m2",
    "column_storage_change_j_m2",
    "residual_j_m2",
    "residual_c_equivalent",
    "parcel_temperature_after_source_c",
];
const COMPONENT_COLUMNS: &str = concat!(
    "step_index,equilibrium,component_code,bulk_before_extraction_wt_percent,",
    "initial_kg_per_initial_kg,retained_after_extraction_kg_per_initial_kg,",
    "fluid_this_step_kg_per_initial_kg,melt_this_step_kg_per_initial_kg,",
    "cumulative_fluid_after_extraction_kg_per_initial_kg,",
    "cumulative_melt_after_extraction_kg_per_initial_kg,inventory_residual_kg_per_initial_kg",
);

#[derive(Clone, Copy)]
pub(crate) enum Table {
    Trajectory,
    Phases,
    Components,
}

impl Table {
    pub(crate) fn parse(name: &str) -> Result<Self, String> {
        match name {
            "trajectory" => Ok(Self::Trajectory),
            "phases" => Ok(Self::Phases),
            "components" => Ok(Self::Components),
            _ => Err("Choose a CSV table: trajectory, phases or components.".into()),
        }
    }
}

pub(crate) fn export(saved: &Value, installed: &[&Pack], table: Table) -> Result<String, String> {
    if label(field(saved, "simulation")?, "format")? != RESULT_FORMAT {
        return Err("Choose a saved coupled burial and extraction project.".into());
    }
    encode(&reopen(saved, installed)?, table)
}

pub(super) fn encode(project: &Value, table: Table) -> Result<String, String> {
    let setup = field(project, "setup")?;
    let assay = field(setup, "assay")?;
    let location = field(field(project, "assay")?, "location")?;
    let formation = field(setup, "formation")?;
    let result = field(project, "simulation")?;
    let model = label(result, "model")?;
    let energetic = model == ENERGETIC_MODEL;
    let (format, columns, extra) = match (table, energetic) {
        (Table::Trajectory, true) => (
            "palikoi-transect-trajectory-csv/1",
            TRAJECTORY_COLUMNS,
            ENERGY_COLUMNS,
        ),
        (Table::Components, true) => (
            "palikoi-transect-components-csv/1",
            COMPONENT_COLUMNS,
            ",garnet_core_this_step_kg_per_initial_kg,cumulative_garnet_core_kg_per_initial_kg",
        ),
        (Table::Trajectory, false) => ("mantlume-transect-csv/1", TRAJECTORY_COLUMNS, ""),
        (Table::Phases, _) => ("mantlume-transect-phases-csv/1", PHASE_COLUMNS, ""),
        (Table::Components, false) => ("mantlume-transect-components-csv/1", COMPONENT_COLUMNS, ""),
    };
    let provenance = [
        csv_text(format),
        csv_text(label(setup, "title")?),
        csv_text(label(setup, "body")?),
        csv_text(label(assay, "sample_id")?),
        csv_text(label(assay, "pack")?),
        csv_text(label(assay, "version")?),
        csv_text(label(assay, "layer")?),
        number(assay, "feature_id")?.to_string(),
        number(location, "latitude")?.to_string(),
        number(location, "longitude")?.to_string(),
        csv_text(label(formation, "pack")?),
        csv_text(label(formation, "version")?),
        csv_text(label(formation, "layer")?),
        number(formation, "feature_id")?.to_string(),
        csv_text(label(formation, "unit_code")?),
        csv_text(label(result, "app_version")?),
        csv_text(model),
        csv_text(label(result, "equilibrium_model")?),
        csv_text(label(result, "thermal_method")?),
    ]
    .join(",");
    let Value::Array(frames) = field(result, "frames")? else {
        return Err("Expected coupled trajectory frames.".into());
    };

    let mut csv = format!("{PROVENANCE_COLUMNS}{columns}{extra}\r\n");
    for (index, frame) in frames.iter().enumerate() {
        match table {
            Table::Trajectory => trajectory_row(&mut csv, &provenance, index, frame, energetic)?,
            Table::Phases => phase_rows(&mut csv, &provenance, index, frame, result)?,
            Table::Components => component_rows(&mut csv, &provenance, index, frame, energetic)?,
        }
    }
    Ok(csv)
}

fn trajectory_row(
    csv: &mut String,
    provenance: &str,
    index: usize,
    frame: &Value,
    energetic: bool,
) -> Result<(), String> {
    let inventory = field(frame, "inventory_after_extraction")?;
    let Value::Object(residuals) = field(inventory, "residual")? else {
        return Err("Expected component inventory residuals.".into());
    };
    let residual = residuals
        .values()
        .filter_map(Value::number)
        .map(f64::abs)
        .fold(0.0, f64::max);
    let Value::Array(phases) = field(frame, "assemblage")? else {
        return Err("Expected phase codes at every trajectory step.".into());
    };
    let phase_codes = phases
        .iter()
        .filter_map(Value::text)
        .collect::<Vec<_>>()
        .join("|");
    let mut row = vec![
        number(frame, "elapsed_myr")?.to_string(),
        number(frame, "age_ma")?.to_string(),
        number(frame, "depth_km")?.to_string(),
        number(frame, "vertical_velocity_km_myr")?.to_string(),
        number(frame, "pressure_gpa")?.to_string(),
        number(frame, "temperature_c")?.to_string(),
        csv_text(frame.get("waypoint").and_then(Value::text).unwrap_or("")),
        csv_text(label(frame, "equilibrium")?),
        csv_text(&phase_codes),
        number(inventory, "total_retained_kg")?.to_string(),
        number(inventory, "total_extracted_fluid_kg")?.to_string(),
        number(inventory, "total_extracted_melt_kg")?.to_string(),
        residual.to_string(),
        number(frame, "max_bulk_balance_residual_wt_percent")?.to_string(),
        index.to_string(),
        number(frame, "bulk_kg_before_extraction")?.to_string(),
    ];
    if energetic {
        let energy = field(frame, "energy")?;
        row.push(number(inventory, "total_sequestered_core_kg")?.to_string());
        for key in ENERGY_FIELDS {
            row.push(number(energy, key)?.to_string());
        }
    }
    write_row(csv, provenance, &row);
    Ok(())
}

fn phase_rows(
    csv: &mut String,
    provenance: &str,
    index: usize,
    frame: &Value,
    result: &Value,
) -> Result<(), String> {
    let Value::Array(phases) = field(frame, "phases")? else {
        return Err("Expected phase amounts at every trajectory step.".into());
    };
    let prefix = format!(
        "{provenance},{index},{}",
        csv_text(label(frame, "equilibrium")?)
    );
    let method = csv_text(label(result, "phase_volume_method")?);
    for phase in phases {
        let volume = |key| match field(phase, key)? {
            Value::Null => Ok(String::new()),
            _ => number(phase, key).map(|amount| amount.to_string()),
        };
        write_row(
            csv,
            &prefix,
            &[
                csv_text(label(phase, "code")?),
                csv_text(label(phase, "name")?),
                method.clone(),
                number(phase, "wt_percent")?.to_string(),
                volume("volume_cm3_per_100g_bulk")?,
                volume("solid_vol_percent")?,
            ],
        );
    }
    Ok(())
}

fn component_rows(
    csv: &mut String,
    provenance: &str,
    index: usize,
    frame: &Value,
    energetic: bool,
) -> Result<(), String> {
    let inventory = field(frame, "inventory_after_extraction")?;
    let bulk = field(frame, "assembled_bulk_wt_percent")?;
    let Value::Object(components) = bulk else {
        return Err("Expected modeled bulk component weights.".into());
    };
    let mut inventories = vec![
        field(inventory, "initial")?,
        field(inventory, "retained")?,
        field(frame, "fluid_extracted_this_step")?,
        field(frame, "melt_extracted_this_step")?,
        field(inventory, "extracted_fluid")?,
        field(inventory, "extracted_melt")?,
        field(inventory, "residual")?,
    ];
    if energetic {
        inventories.extend([
            field(frame, "garnet_core_isolated_this_step")?,
            field(inventory, "sequestered_core_kg_per_initial_kg")?,
        ]);
    }
    let prefix = format!(
        "{provenance},{index},{}",
        csv_text(label(frame, "equilibrium")?)
    );
    for component in components.keys() {
        let mut row = vec![csv_text(component), number(bulk, component)?.to_string()];
        for values in &inventories {
            row.push(number(values, component)?.to_string());
        }
        write_row(csv, &prefix, &row);
    }
    Ok(())
}

fn write_row(csv: &mut String, prefix: &str, columns: &[String]) {
    csv.push_str(prefix);
    for column in columns {
        csv.push(',');
        csv.push_str(column);
    }
    csv.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::csv_text;
    use crate::data::csv_rows;

    #[test]
    fn preserves_quoted_text_and_neutralizes_spreadsheet_formulas() {
        let title = "Whetstone, \"Layer 3\"\nG2";
        let input = format!("{},{},-77.8\r\n", csv_text(title), csv_text("  =1+1"));
        assert_eq!(
            csv_rows(&input).unwrap(),
            vec![vec![title, "'  =1+1", "-77.8"]]
        );
    }
}
