use crate::crystal::Crystal;
use crate::data::{self, Body, ROCK_CLASSES};
use crate::experiment;
use crate::export::{PARAMETERS, parse_scenario, run_json, scenario_fields};
use crate::json::{Value, parse};
use crate::packs::{self, Pack};
use crate::science::{Scenario, simulate};
use crate::{
    aluminosilicate, metabasite, metamorphic, metapelite, petrology, sulfate, timescale, whole_rock,
};
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

mod entrypoints;

const PROTOCOL: &str = "2025-11-25";
const LEGACY_PROTOCOL: &str = "2025-03-26";
const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;

fn tool(name: &str, description: &str, input: Value, structured_schema: bool) -> Value {
    let creates_pack = name == "create_ingest_pack";
    let mutates_or_external = creates_pack
        || matches!(
            name,
            "execute_study_run" | "extract_external_data" | "fetch_remote_dataset"
        );
    let mut fields = vec![
        ("name", name.into()),
        ("description", description.into()),
        ("inputSchema", input),
        (
            "annotations",
            Value::object([
                ("readOnlyHint", Value::Bool(!mutates_or_external)),
                ("destructiveHint", Value::Bool(false)),
                (
                    "idempotentHint",
                    Value::Bool(!mutates_or_external || name == "execute_study_run"),
                ),
                ("openWorldHint", Value::Bool(name == "fetch_remote_dataset")),
            ]),
        ),
    ];
    if structured_schema {
        fields.push(("outputSchema", output_schema(name)));
    }
    Value::object(fields)
}

fn output_schema(name: &str) -> Value {
    let properties: &[(&str, &str)] = match name {
        "list_atlas_packs" | "list_atlas_catalog" | "inspect_atlas_packs" => &[("packs", "array")],
        "list_geology_sources" => &[("sources", "array")],
        "verify_atlas_pack" => &[("id", "string"), ("version", "string"), ("layers", "array")],
        "list_project_assays" => &[("assays", "array")],
        "read_terrain_profile" => &[("csv", "string")],
        "sniff_data_file" => &[
            ("format", "string"),
            ("recipe", "object"),
            ("source_sha256", "string"),
        ],
        "preview_ingest_mapping" => &[
            ("format", "string"),
            ("records", "array"),
            ("recipe_sha256", "string"),
        ],
        "create_ingest_pack" => &[("format", "string"), ("files_sha256", "object")],
        "extract_external_data" => &[
            ("format", "string"),
            ("algorithm", "string"),
            ("source_sha256", "string"),
            ("data", "object"),
        ],
        "fetch_remote_dataset" => &[("format", "string")],
        "convert_coordinates"
        | "run_calibration_attribution"
        | "run_nested_sampling"
        | "run_joint_inversion"
        | "analyze_structural_fabric"
        | "invert_paleostress"
        | "restore_cross_section"
        | "analyze_stable_isotopes"
        | "run_radiogenic_isotopes"
        | "run_york_isochron"
        | "run_cosmogenic_exposure"
        | "analyze_seismic_catalog"
        | "decompose_moment_tensor"
        | "analyze_crustal_seismology"
        | "invert_potential_field"
        | "invert_section_thermal"
        | "analyze_gnss_strain"
        | "invert_okada_slip"
        | "simulate_groundwater_2d"
        | "run_kinetic_reactive_transport"
        | "analyze_paleomag_demag"
        | "analyze_paleomag_directions"
        | "build_implicit_model_3d"
        | "slice_implicit_model_3d"
        | "run_geostatistics_3d"
        | "audit_study_consistency" => &[
            ("format", "string"),
            ("app_version", "string"),
            ("request", "object"),
            ("request_sha256", "string"),
            ("result", "object"),
        ],
        "verify_saved_bundle" => &[
            ("format", "string"),
            ("status", "string"),
            ("files_checked", "integer"),
            ("digests_verified", "integer"),
            ("replays_verified", "integer"),
            ("failures", "array"),
            ("report_sha256", "string"),
        ],
        "audit_data_quality" => &[
            ("format", "string"),
            ("findings", "array"),
            ("diagnostics", "object"),
        ],
        "run_geochron_summary"
        | "compare_age_distributions"
        | "run_upb_concordia"
        | "run_luhf_evolution" => &[
            ("format", "string"),
            ("model", "string"),
            ("result", "object"),
        ],
        "export_project_transect" => &[("csv", "string"), ("table", "string")],
        "sample_phase_diagram" => &[
            ("format", "string"),
            ("method", "string"),
            ("sections", "array"),
        ],
        "run_coupled_transect" => &[
            ("format", "string"),
            ("model", "string"),
            ("frames", "array"),
        ],
        "simulate_calcite" => &[
            ("model", "string"),
            ("inputs", "object"),
            ("points", "array"),
        ],
        _ => &[],
    };
    let mut schema = vec![("type", "object".into())];
    if !properties.is_empty() {
        schema.push((
            "properties",
            Value::object(
                properties
                    .iter()
                    .map(|&(key, kind)| (key, Value::object([("type", kind.into())]))),
            ),
        ));
        schema.push((
            "required",
            Value::Array(properties.iter().map(|&(key, _)| key.into()).collect()),
        ));
    }
    Value::object(schema)
}

fn schema(properties: Value) -> Value {
    schema_with_required(properties, &[])
}

fn required_schema(
    fields: impl IntoIterator<Item = (&'static str, Value)>,
    required: &[&str],
) -> Value {
    schema_with_required(Value::object(fields), required)
}

fn schema_with_required(properties: Value, required: &[&str]) -> Value {
    let mut fields = vec![
        ("type", "object".into()),
        ("properties", properties),
        ("additionalProperties", Value::Bool(false)),
    ];
    if !required.is_empty() {
        fields.push((
            "required",
            Value::Array(required.iter().copied().map(Value::from).collect()),
        ));
    }
    Value::object(fields)
}

fn pack_schema(fields: impl IntoIterator<Item = (&'static str, Value)>, keys: &[&str]) -> Value {
    let properties = Value::object(
        [
            ("pack_id", Value::object([("type", "string".into())])),
            ("version", Value::object([("type", "string".into())])),
        ]
        .into_iter()
        .chain(fields),
    );
    let mut required = vec!["pack_id", "version"];
    required.extend_from_slice(keys);
    schema_with_required(properties, &required)
}

fn tool_list(protocol: &str) -> Value {
    let tool =
        |name, description, input| tool(name, description, input, protocol != LEGACY_PROTOCOL);
    let numeric =
        |doc: &str| Value::object([("type", "number".into()), ("description", doc.into())]);
    let params = PARAMETERS
        .iter()
        .map(|(name, desc, _)| ((*name).into(), numeric(desc)))
        .collect();
    let mut tools = vec![
        tool(
            "list_sources",
            "List offline scientific layers with publisher links and scope.",
            schema(Value::object([])),
        ),
        tool(
            "list_atlas_packs",
            "List the locally registered offline packs and their layer provenance.",
            schema(Value::object([])),
        ),
        tool(
            "list_atlas_catalog",
            "List curated offline packs, their survey or terrain coverage and their source and acquisition links.",
            schema(Value::object([])),
        ),
        tool(
            "list_geology_sources",
            "List public geology and mission data catalogs with coverage, record levels, metadata and import options.",
            schema(Value::object([])),
        ),
        tool(
            "verify_atlas_pack",
            "Validate all layers in a registered pack. An optional preset checks the curated pack identity.",
            pack_schema(
                [("preset", Value::object([("type", "string".into())]))],
                &[],
            ),
        ),
        tool(
            "read_terrain_profile",
            "Sample a registered elevation grid along a geodesic. Returns the same provenance and CSV as atlas profile.",
            pack_schema(
                [
                    ("layer", Value::object([("type", "string".into())])),
                    ("start_latitude", numeric("Start latitude in degrees.")),
                    (
                        "start_longitude",
                        numeric("Start east longitude in degrees."),
                    ),
                    ("end_latitude", numeric("End latitude in degrees.")),
                    ("end_longitude", numeric("End east longitude in degrees.")),
                    (
                        "samples",
                        Value::object([
                            ("type", "integer".into()),
                            ("minimum", 2.0.into()),
                            ("maximum", 20_000.0.into()),
                        ]),
                    ),
                ],
                &[
                    "layer",
                    "start_latitude",
                    "start_longitude",
                    "end_latitude",
                    "end_longitude",
                    "samples",
                ],
            ),
        ),
        tool(
            "list_project_assays",
            "List georeferenced assays and their sources in the registered atlas packs.",
            schema(Value::object([])),
        ),
        tool(
            "open_project",
            "Verify the pinned records and replay a saved project offline.",
            required_schema(
                [("project", Value::object([("type", "object".into())]))],
                &["project"],
            ),
        ),
        tool(
            "migrate_project",
            "Verify and return a pack-pinned copy of a saved project, matching project migrate.",
            required_schema(
                [("project", Value::object([("type", "object".into())]))],
                &["project"],
            ),
        ),
        tool(
            "export_project_transect",
            "Verify a saved coupled project and return the requested trajectory, phases or components CSV.",
            required_schema(
                [
                    ("project", Value::object([("type", "object".into())])),
                    (
                        "table",
                        Value::object([
                            ("type", "string".into()),
                            (
                                "enum",
                                Value::Array(
                                    ["trajectory", "phases", "components"]
                                        .into_iter()
                                        .map(Value::from)
                                        .collect(),
                                ),
                            ),
                        ]),
                    ),
                ],
                &["project"],
            ),
        ),
        tool(
            "researcher_inventory",
            "Search the frozen Earth and planetary researcher inventory by name, subfield, identifier or rank:N.",
            schema(Value::object([(
                "query",
                Value::object([("type", "string".into())]),
            )])),
        ),
        tool(
            "literature_dataset_inventory",
            "Search publisher-listed dataset DOIs, names, creators, terms and the verified model-use status.",
            schema(Value::object([(
                "query",
                Value::object([("type", "string".into())]),
            )])),
        ),
        tool(
            "read_toluca_assays",
            "Read the cited PANGAEA whole-rock assay rows and original units.",
            schema(Value::object([(
                "sample_id",
                Value::object([("type", "string".into())]),
            )])),
        ),
        tool(
            "run_toluca_assay_mixing",
            "Simulate conservative mixing of two published Toluca whole-rock assays using a fraction between zero and one for the second specimen.",
            experiment_args(example_schema(
                crate::toluca_mixing::FORMAT,
                "reference_toluca_assay_mixing",
                &[
                    ("first_sample", "string"),
                    ("second_sample", "string"),
                    ("mass_fractions_of_second", "array"),
                ],
                &[],
            )),
        ),
        tool(
            "read_subsurface_section",
            "Project installed Earth boreholes along a finite section. Returns source records, reported index lengths or logged runs, and content digests.",
            pack_schema(
                [
                    ("layer", Value::object([("type", "string".into())])),
                    ("start_latitude", numeric("Start latitude in degrees.")),
                    (
                        "start_longitude",
                        numeric("Start east longitude in degrees."),
                    ),
                    ("end_latitude", numeric("End latitude in degrees.")),
                    ("end_longitude", numeric("End east longitude in degrees.")),
                    (
                        "max_offset_m",
                        numeric("Maximum absolute cross-track distance in metres."),
                    ),
                ],
                &[
                    "layer",
                    "start_latitude",
                    "start_longitude",
                    "end_latitude",
                    "end_longitude",
                    "max_offset_m",
                ],
            ),
        ),
        tool(
            "read_atlas_feature",
            "Read the stored source attributes of one vector feature by original numeric ID.",
            pack_schema(
                [
                    ("layer", Value::object([("type", "string".into())])),
                    ("feature_id", Value::object([("type", "integer".into())])),
                ],
                &["layer", "feature_id"],
            ),
        ),
        tool(
            "read_paper_evidence",
            "Replay a saved project against installed packs and return the pinned study, local area records, citations, equations and scientific tables.",
            schema(Value::object([
                ("project", Value::object([("type", "object".into())])),
                (
                    "radius_km",
                    numeric(
                        "Search radius for area point records in kilometres. The default is 25, with a supported range from 0.1 to 500.",
                    ),
                ),
            ])),
        ),
        tool(
            "read_analysis_paper_evidence",
            "Verify a scientific receipt and return manuscript evidence with source pins.",
            required_schema(
                [("receipt", Value::object([("type", "object".into())]))],
                &["receipt"],
            ),
        ),
        tool(
            "read_study_observations",
            "Inspect local source records by layer at a map anchor. Includes proximity, original units, uncertainty and coverage gaps.",
            schema(Value::object([
                ("body", Value::object([("type", "string".into())])),
                (
                    "site",
                    Value::object([
                        ("type", "object".into()),
                        (
                            "properties",
                            Value::object([
                                ("latitude", numeric("Latitude in degrees.")),
                                ("longitude", numeric("East longitude in degrees.")),
                            ]),
                        ),
                        (
                            "required",
                            Value::Array(vec!["latitude".into(), "longitude".into()]),
                        ),
                        ("additionalProperties", Value::Bool(false)),
                    ]),
                ),
                (
                    "radius_km",
                    numeric("Point search radius in kilometres. Defaults to 25."),
                ),
            ])),
        ),
        tool(
            "run_coupled_cooling_ages",
            "Replay a pinned coupled transect and compare radial diffusion cooling ages and phase observations.",
            schema(Value::object([
                ("project", Value::object([("type", "object".into())])),
                ("observations", Value::object([("type", "object".into())])),
            ])),
        ),
        tool(
            "preview_study_run",
            "Prepare a sensitivity or competing-hypothesis suite for a saved coupled transect. Returns the plan and its exact approval digest.",
            schema(Value::object([
                ("project", Value::object([("type", "object".into())])),
                ("suite", Value::object([("type", "object".into())])),
                (
                    "water_g_per_100g_dry",
                    numeric("Proposed retained water in grams per 100 grams of dry oxides."),
                ),
                (
                    "parameter",
                    Value::object([
                        ("type", "string".into()),
                        (
                            "enum",
                            Value::Array(
                                [
                                    "h2o_g_per_100g_dry",
                                    "fe3_fraction",
                                    "fluid_rate_per_myr",
                                    "melt_rate_per_myr",
                                    "base_temperature_c",
                                ]
                                .into_iter()
                                .map(Value::from)
                                .collect(),
                            ),
                        ),
                    ]),
                ),
                (
                    "proposed",
                    numeric("Proposed value in the selected parameter's documented units."),
                ),
            ])),
        ),
        tool(
            "analyze_study_observations",
            "Replay pinned observations and calculate a supported Dorset age correlation or Balfour steady conductive control with explicit assumptions.",
            required_schema(
                [
                    ("observations", Value::object([("type", "object".into())])),
                    ("assumptions", Value::object([("type", "object".into())])),
                ],
                &["observations", "assumptions"],
            ),
        ),
        tool(
            "execute_study_run",
            "Run the coupled sensitivity or hypothesis suite after the user approves the exact preview digest.",
            schema(Value::object([
                ("project", Value::object([("type", "object".into())])),
                ("plan", Value::object([("type", "object".into())])),
                (
                    "approved_plan_sha256",
                    Value::object([("type", "string".into())]),
                ),
            ])),
        ),
        tool(
            "replay_study_run",
            "Reopen a saved study receipt against its pinned packs and recompute the comparison.",
            schema(Value::object([(
                "receipt",
                Value::object([("type", "object".into())]),
            )])),
        ),
        tool(
            "reconstruct_plate_points",
            "Reconstruct present-day Earth coordinates with explicit plate IDs and ages in Ma. Returns the frame, model digest and rotation chain for each point.",
            pack_schema(
                [(
                    "points",
                    Value::object([
                        ("type", "array".into()),
                        (
                            "items",
                            Value::object([
                                ("type", "object".into()),
                                (
                                    "properties",
                                    Value::object([
                                        ("latitude", numeric("Present-day latitude in degrees.")),
                                        (
                                            "longitude",
                                            numeric("Present-day east longitude in degrees."),
                                        ),
                                        ("age_ma", numeric("Millions of years before present.")),
                                        ("plate_id", Value::object([("type", "integer".into())])),
                                    ]),
                                ),
                                (
                                    "required",
                                    Value::Array(
                                        ["latitude", "longitude", "age_ma", "plate_id"]
                                            .into_iter()
                                            .map(Value::from)
                                            .collect(),
                                    ),
                                ),
                            ]),
                        ),
                    ]),
                )],
                &["points"],
            ),
        ),
        tool(
            "read_plate_topology",
            "Read a pinned whole-Ma Earth topology. Returns typed boundary and deformation-network counts and optional geometry.",
            pack_schema(
                [
                    ("age_ma", Value::object([("type", "integer".into())])),
                    (
                        "include_geometry",
                        Value::object([("type", "boolean".into())]),
                    ),
                ],
                &["age_ma"],
            ),
        ),
        tool(
            "read_plate_kinematics",
            "Compute finite stage motion, centered velocity and nearest pinned paleo-trench and ridge.",
            pack_schema(
                [(
                    "points",
                    Value::object([
                        ("type", "array".into()),
                        ("minItems", 1.0.into()),
                        ("maxItems", 64.0.into()),
                        (
                            "items",
                            required_schema(
                                [
                                    ("latitude", numeric("Present-day latitude in degrees.")),
                                    (
                                        "longitude",
                                        numeric("Present-day east longitude in degrees."),
                                    ),
                                    ("plate_id", Value::object([("type", "integer".into())])),
                                    ("older_ma", numeric("Older end of stage interval.")),
                                    ("younger_ma", numeric("Younger end of stage interval.")),
                                    (
                                        "topology_age_ma",
                                        Value::object([("type", "integer".into())]),
                                    ),
                                ],
                                &[
                                    "latitude",
                                    "longitude",
                                    "plate_id",
                                    "older_ma",
                                    "younger_ma",
                                    "topology_age_ma",
                                ],
                            ),
                        ),
                    ]),
                )],
                &["points"],
            ),
        ),
        tool(
            "earth_timescale",
            "Read the versioned Earth geological timescale or find the published intervals for an age.",
            schema(Value::object([(
                "age_ma",
                numeric(
                    "Optional age in millions of years before present. Omit it to get the full chart.",
                ),
            )])),
        ),
        tool(
            "run_geochron_summary",
            "Calculate weighted age statistics from a pinned point layer or an explicit measurement request. Preserve all selected ages and their exclusion reasons.",
            geochron_pack_or_request("weighted"),
        ),
        tool(
            "compare_age_distributions",
            "Calculate adaptive KDEs, PDPs, empirical provenance distances and a Wasserstein MDS embedding for dated samples.",
            required_schema([("request", geochron_request("compare"))], &["request"]),
        ),
        tool(
            "run_upb_concordia",
            "Sample Wetherill or Tera–Wasserburg concordia and optionally fit York discordia with correlated analytical errors.",
            required_schema([("request", geochron_request("concordia"))], &["request"]),
        ),
        tool(
            "run_luhf_evolution",
            "Recalculate initial hafnium composition, epsilon Hf and one- and two-stage model ages from measured Lu–Hf spots or a pinned Geoscience Australia layer.",
            geochron_pack_or_request("luhf"),
        ),
        tool(
            "inspect_atlas_packs",
            "Read exact polygon attributes, nearby line or point records, and numerical grid samples from installed packs.",
            schema(Value::object([
                (
                    "body",
                    Value::object([
                        ("type", "string".into()),
                        ("description", "Name of the atlas body.".into()),
                    ]),
                ),
                (
                    "latitude",
                    numeric("Geographic or planetocentric latitude in degrees."),
                ),
                ("longitude", numeric("Longitude in degrees east.")),
            ])),
        ),
        tool(
            "lookup_earth_lithology",
            "Read the GLiM class for a terrestrial coordinate in the generalized 0.5 degree land raster.",
            schema(Value::object([
                ("latitude", numeric("Geographic latitude in degrees.")),
                ("longitude", numeric("Longitude in degrees east.")),
            ])),
        ),
        tool(
            "lookup_map_unit",
            "Inspect an offline geology layer for Earth, Moon or Mars using latitude and east longitude.",
            schema(Value::object([
                (
                    "body",
                    Value::object([
                        ("type", "string".into()),
                        ("description", "Earth, Moon or Mars.".into()),
                    ]),
                ),
                (
                    "latitude",
                    numeric("Geographic or planetocentric latitude in degrees."),
                ),
                ("longitude", numeric("Longitude in degrees east.")),
            ])),
        ),
        tool(
            "find_places",
            "Search offline named features and significant volcano locations by name.",
            schema(Value::object([
                (
                    "body",
                    Value::object([
                        ("type", "string".into()),
                        ("description", "Select an atlas body.".into()),
                    ]),
                ),
                (
                    "query",
                    Value::object([
                        ("type", "string".into()),
                        (
                            "description",
                            "Case-insensitive place name or substring. Returns up to 50 matches."
                                .into(),
                        ),
                    ]),
                ),
            ])),
        ),
        tool(
            "reference_case",
            "Read the complete default calcite scenario and input conventions.",
            schema(Value::object([])),
        ),
        tool(
            "reference_experiment",
            "Return a complete temperature-comparison experiment that can be edited and passed to run_calcite_experiment.",
            schema(Value::object([])),
        ),
        tool(
            "reference_sulfate_experiment",
            "Return editable water-mixing and sulfate equilibrium cases.",
            schema(Value::object([])),
        ),
        tool(
            "reference_trace_petrology_experiment",
            "Return the Apollo 15 trace chemistry and experimental mineral–melt partition example.",
            schema(Value::object([])),
        ),
        tool(
            "reference_metamorphic_path",
            "Return the mapped Leven Schist Formation path at Glen Roy with a measured modal sample and editable tectonic inputs.",
            schema(Value::object([])),
        ),
        tool(
            "reference_whole_rock_path",
            "Return the Glen Roy whole-rock XRF scenario with an editable tectonic pressure–temperature path.",
            schema(Value::object([])),
        ),
        tool(
            "reference_metapelite_path",
            "Return an editable whole-rock assay and P–T path with water and iron oxidation controls.",
            schema(Value::object([])),
        ),
        tool(
            "reference_metabasite_path",
            "Return the Acebuches reference or the 16LZWX2 held-out experimental capsule waypoints.",
            schema(Value::object([(
                "bulk_reference",
                Value::object([
                    ("type", "string".into()),
                    (
                        "description",
                        "Either acebuches-amphibolite (default) or eastern-himalaya-16lzwx2."
                            .into(),
                    ),
                ]),
            )])),
        ),
        tool(
            "simulate_calcite",
            "Integrate a buffered calcite trajectory at 25 degrees Celsius. Uses a fixed pH and ionic strength and returns molal concentrations.",
            schema(Value::Object(params)),
        ),
        tool(
            "run_calcite_experiment",
            "Compare local water–calcite runs with temperature and optional version-pinned Earth atlas evidence.",
            experiment_args(experiment_input_schema()),
        ),
        tool(
            "run_sulfate_experiment",
            "Solve aqueous sulfate equilibrium with gypsum, anhydrite, barite and celestite.",
            experiment_args(example_schema(
                sulfate::FORMAT,
                "reference_sulfate_experiment",
                &[("waters", "array"), ("cases", "array")],
                &[],
            )),
        ),
        tool(
            "run_trace_petrology_experiment",
            "Compare batch melting, fractional melting and Rayleigh crystallization using trace chemistry and mineral/melt coefficients.",
            experiment_args(example_schema(
                petrology::FORMAT,
                "reference_trace_petrology_experiment",
                &[
                    ("body", "string"),
                    ("starting_material", "object"),
                    ("partition_data", "array"),
                    ("cases", "array"),
                ],
                &[],
            )),
        ),
        tool(
            "run_metamorphic_path",
            "Calculate the stable Al₂SiO₅ minerals along a tectonic pressure–temperature path for a mapped formation and measured mineral pool.",
            experiment_args(example_schema(
                metamorphic::FORMAT,
                "reference_metamorphic_path",
                &[
                    ("site", "object"),
                    ("formation", "object"),
                    ("material", "object"),
                    ("tectonics", "object"),
                ],
                &[("steps_per_segment", "integer")],
            )),
        ),
        tool(
            "run_whole_rock_path",
            "Evaluate stable phase assemblages and mass fractions along a tectonic path for the pinned Glen Roy bulk. Results distinguish reference points, interpolated amounts and mixed-assemblage boundaries.",
            experiment_args(example_schema(
                whole_rock::FORMAT,
                "reference_whole_rock_path",
                &[
                    ("site", "object"),
                    ("formation", "object"),
                    ("bulk_reference", "string"),
                    ("tectonics", "object"),
                ],
                &[("steps_per_segment", "integer")],
            )),
        ),
        tool(
            "run_metapelite_path",
            "Minimize Gibbs energy offline along pressure–temperature or tectonic knots. Defaults to metapelite-gibbs-minimization/v2. Specify equilibrium_model to choose v1 for archived comparisons.",
            experiment_args(metapelite_input_schema()),
        ),
        tool(
            "sample_phase_diagram",
            "Sample pressure–temperature sections along a metapelite path and vary retained water and ferric iron. Set adaptive to refine sampled phase-change brackets.",
            required_schema(
                [
                    ("experiment", metapelite_input_schema()),
                    (
                        "adaptive",
                        Value::object([
                            ("type", "boolean".into()),
                            ("default", Value::Bool(false)),
                        ]),
                    ),
                ],
                &["experiment"],
            ),
        ),
        tool(
            "run_coupled_transect",
            "Run a formation-bound burial, heat transport, equilibration and extraction request. Use the request embedded in a saved coupled project's simulation to start from its bound assay and coordinates.",
            experiment_args(coupled_input_schema()),
        ),
        tool(
            "run_metabasite_path",
            "Evaluate a pinned amphibolite bulk or a user-prepared equilibrium grid along a P–T path. Returns phase amounts, chemistry, computational support and matching experimental observations where available.",
            experiment_args(example_schema(
                metabasite::FORMAT,
                "reference_metabasite_path",
                &[("bulk_reference", "string"), ("path", "object")],
                &[
                    ("steps_per_segment", "integer"),
                    ("local_equilibrium_grid", "object"),
                ],
            )),
        ),
        tool(
            "inspect_calcite",
            "Read published unit cell vectors in angstroms and symmetry-expanded atom positions.",
            schema(Value::object([])),
        ),
    ];
    tools.extend(crate::research::WORKFLOWS.iter().map(|workflow| {
        let properties = Value::object(workflow.required.iter().chain(workflow.optional).map(
            |&(key, kind)| {
                let types = kind.split_once("-or-").map_or_else(
                    || kind.into(),
                    |(first, second)| Value::Array(vec![first.into(), second.into()]),
                );
                (key, Value::object([("type", types)]))
            },
        ));
        let required = Value::Array(
            workflow
                .required
                .iter()
                .map(|&(key, _)| key.into())
                .collect(),
        );
        tool(
            workflow.tool,
            workflow.description,
            required_schema(
                [(
                    "request",
                    Value::object([
                        ("type", "object".into()),
                        ("properties", properties),
                        ("required", required),
                        ("additionalProperties", Value::Bool(false)),
                    ]),
                )],
                &["request"],
            ),
        )
    }));
    let path = || ("path", Value::object([("type", "string".into())]));
    let recipe = || ("recipe", Value::object([("type", "object".into())]));
    tools.extend([
        tool(
            "sniff_data_file",
            "Inspect a local delimited or fixed-width table and propose a mapping.",
            required_schema([path()], &["path"]),
        ),
        tool(
            "preview_ingest_mapping",
            "Apply a proposed mapping to the first 20 rows of a local source.",
            required_schema([path(), recipe()], &["path", "recipe"]),
        ),
        tool(
            "create_ingest_pack",
            "Create a new offline pack with source bytes, mapping and normalized rows.",
            required_schema(
                [
                    path(),
                    recipe(),
                    ("destination", Value::object([("type", "string".into())])),
                ],
                &["path", "recipe", "destination"],
            ),
        ),
        tool(
            "verify_ingest_pack",
            "Verify the source, recipe and normalized records by SHA-256 and replay.",
            required_schema([path()], &["path"]),
        ),
        tool(
            "audit_data_quality",
            "Read a dataset, verify available pins and screen chemistry, locations and data completeness.",
            required_schema(
                [
                    path(),
                    ("include_plots", Value::object([("type", "boolean".into())])),
                    ("pack_paths", Value::object([
                        ("type", "array".into()), ("items", Value::object([("type", "string".into())])),
                    ])),
                ],
                &["path"],
            ),
        ),
        tool(
            "verify_saved_bundle",
            "Verify SHA-256 digests and offline deterministic replay of a saved Palikoi receipt, paper evidence, or bundle directory.",
            required_schema(
                [
                    path(),
                    ("pack_paths", Value::object([
                        ("type", "array".into()), ("items", Value::object([("type", "string".into())])),
                    ])),
                ],
                &["path"],
            ),
        ),
        tool(
            "extract_external_data",
            "Delegate MiniSEED, SAC, SEG-Y, NetCDF-4/HDF5, Parquet, DuckDB, SQL, XLSX, SQLite, GeoPackage, Shapefile, PostgreSQL or multi-band/projected GeoTIFF extraction to palikoi-ingest.",
            required_schema(
                [
                    ("mode", Value::object([("type", "string".into())])),
                    path(),
                    ("table", Value::object([("type", "string".into())])),
                    ("limit", Value::object([("type", "integer".into())])),
                    ("variable", Value::object([("type", "string".into())])),
                    ("first_row", Value::object([("type", "integer".into())])),
                    ("last_row", Value::object([("type", "integer".into())])),
                    ("sheets", Value::object([
                        ("type", "array".into()), ("items", Value::object([("type", "string".into())])),
                    ])),
                    ("dbf_path", Value::object([("type", "string".into())])),
                    ("prj_path", Value::object([("type", "string".into())])),
                    ("connection_env", Value::object([("type", "string".into())])),
                    ("target", Value::object([("type", "string".into())])),
                    ("destination", Value::object([("type", "string".into())])),
                    ("units", Value::object([("type", "string".into())])),
                    ("datum", Value::object([("type", "string".into())])),
                    ("quantity", Value::object([("type", "string".into())])),
                    ("band", Value::object([("type", "integer".into())])),
                    ("reproject", Value::object([("type", "string".into())])),
                    ("trace_limit", Value::object([("type", "integer".into())])),
                ],
                &["mode", "path"],
            ),
        ),
        tool(
            "fetch_remote_dataset",
            "Preview a remote HTTPS capture plan with SHA-256 digest approval, or execute a chunked/paginated capture once approve_sha256 matches plan_sha256.",
            required_schema(
                [
                    ("url", Value::object([("type", "string".into())])),
                    ("destination", Value::object([("type", "string".into())])),
                    ("max_bytes", Value::object([("type", "integer".into())])),
                    ("pagination", Value::object([("type", "string".into())])),
                    ("max_pages", Value::object([("type", "integer".into())])),
                    ("page_size", Value::object([("type", "integer".into())])),
                    ("auth_env", Value::object([("type", "string".into())])),
                    ("auth_header", Value::object([("type", "string".into())])),
                    ("approve_sha256", Value::object([("type", "string".into())])),
                ],
                &["url", "destination"],
            ),
        ),
    ]);
    tools.push(tool("run_paleobio_analysis", "Reconstruct pinned PBDB collections and estimate midpoint diversity from the selected sample.",
        required_schema([("request", schema(Value::object([
            ("fossils", schema(Value::object([]))), ("plate_model", schema(Value::object([]))),
            ("layer", Value::object([("type", "string".into())])),
            ("assignments", Value::object([("type", "array".into())])),
            ("quorum", numeric("Target occurrence-frequency coverage.")),
            ("trials", Value::object([("type", "integer".into())])),
            ("seed", Value::object([("type", "integer".into())])),
            ("sampling_unit", Value::object([("type", "string".into())])),
        ])))], &["request"])));
    tools.push(tool("run_live_gibbs", "Run the shared live Gibbs minimizer with a SHA-256-pinned metabasite or igneous calibration.",
        experiment_args(Value::object([
            ("type", "object".into()),
            ("required", Value::Array(["format", "source", "calibration", "calibration_sha256", "bulk_wt_percent", "waypoints"]
                .into_iter().map(Value::from).collect())),
        ]))));
    Value::object([("tools", Value::Array(tools))])
}

fn experiment_args(input: Value) -> Value {
    Value::object([
        ("type", "object".into()),
        ("properties", Value::object([("experiment", input)])),
        ("required", Value::Array(vec!["experiment".into()])),
        ("additionalProperties", Value::Bool(false)),
    ])
}

fn metapelite_input_schema() -> Value {
    example_schema(
        metapelite::FORMAT,
        "reference_metapelite_path",
        &[("bulk", "object"), ("conditions", "object")],
        &[
            ("path", "object"),
            ("tectonics", "object"),
            ("site", "object"),
            ("formation", "object"),
            ("evidence", "array"),
            ("steps_per_segment", "integer"),
            (metapelite::METHOD_FIELD, "string"),
        ],
    )
}

fn geochron_request(mode: &str) -> Value {
    let typed = |name: &str| Value::object([("type", name.into())]);
    let rows = Value::object([
        ("type", "array".into()),
        ("items", typed("object")),
        ("minItems", 1.0.into()),
    ]);
    match mode {
        "compare" => required_schema(
            [("samples", rows), ("age_grid", typed("object"))],
            &["samples"],
        ),
        "concordia" => required_schema(
            [
                ("source", Value::object([])),
                ("axes", typed("string")),
                ("measurements", rows),
                ("minimum_age_ma", typed("number")),
                ("maximum_age_ma", typed("number")),
                ("curve_points", typed("integer")),
                ("fit_discordia", typed("boolean")),
            ],
            &["source", "axes"],
        ),
        "luhf" => required_schema(
            [
                ("source", Value::object([])),
                ("measurements", rows),
                ("excluded", typed("array")),
                ("crust_lu_hf", typed("number")),
                ("crust_lu_hf_2sigma", typed("number")),
            ],
            &["source", "measurements"],
        ),
        _ => required_schema(
            [
                ("source", Value::object([])),
                ("measurements", rows),
                ("filter", typed("object")),
                ("outlier_method", typed("string")),
            ],
            &["source", "measurements"],
        ),
    }
}

fn geochron_pack_or_request(mode: &str) -> Value {
    let mut pack_fields = vec![("layer", Value::object([("type", "string".into())]))];
    if mode == "weighted" {
        pack_fields.push(("filter", Value::object([("type", "object".into())])));
    }
    Value::object([
        ("type", "object".into()),
        (
            "oneOf",
            Value::Array(vec![
                required_schema([("request", geochron_request(mode))], &["request"]),
                pack_schema(pack_fields, &["layer"]),
            ]),
        ),
    ])
}

fn coupled_input_schema() -> Value {
    example_schema(
        metapelite::coupled::FORMAT,
        "open_project",
        &[
            ("bulk", "object"),
            ("conditions", "object"),
            ("site", "object"),
            ("formation", "object"),
            ("transect", "object"),
            ("burial_history", "object"),
            ("overburden", "object"),
            ("thermal_column", "object"),
            ("extraction", "object"),
        ],
        &[
            ("evidence", "array"),
            ("coupled_model", "string"),
            ("thermal_coupling", "object"),
            ("fractionation", "object"),
            (metapelite::METHOD_FIELD, "string"),
        ],
    )
}

fn example_schema(
    format: &str,
    reference: &str,
    fields: &[(&str, &str)],
    optional: &[(&str, &str)],
) -> Value {
    let mut properties = std::collections::BTreeMap::from([
        ("format".into(), Value::object([("const", format.into())])),
        ("site".into(), Value::object([("type", "object".into())])),
        ("evidence".into(), Value::object([("type", "array".into())])),
    ]);
    for (name, kind) in fields.iter().chain(optional) {
        properties.insert((*name).into(), Value::object([("type", (*kind).into())]));
    }
    let required = std::iter::once("format").chain(fields.iter().map(|(name, _)| *name));
    Value::object([
        ("type", "object".into()),
        ("description", format!("Request format {format}. Call {reference} for the complete editable request and field names.").into()),
        ("required", Value::Array(required.map(Value::from).collect())),
        ("properties", Value::Object(properties)),
        ("additionalProperties", Value::Bool(false)),
    ])
}

fn experiment_input_schema() -> Value {
    let doc = |kind: &str, description: &str| {
        Value::object([("type", kind.into()), ("description", description.into())])
    };
    Value::object([
        ("type", "object".into()),
        ("description", "A mantlume-calcite-experiment/1 request. See the Scenario Experiments guide and editable examples in the Palikoi repository.".into()),
        ("required", Value::Array(["format", "water", "cases"].into_iter().map(Value::from).collect())),
        ("properties", Value::object([
            ("format", Value::object([("const", experiment::FORMAT.into())])),
            ("site", doc("object", "Optional Earth latitude and east longitude in degrees. Required when binding atlas evidence.")),
            ("water", doc("object", "A source string and all eight buffered calcite inputs, as listed by reference_case. Supply measured values or explicit assumptions.")),
            ("evidence", doc("array", "Optional observations identified by pack, version, layer and purpose.")),
            ("cases", doc("array", "One to sixteen named cases. Each specifies temperature_c or a geothermal profile and optional calcite input overrides.")),
            ("frames", doc("integer", "Optional 2–181 output frames per case.")),
        ])),
        ("additionalProperties", Value::Bool(false)),
    ])
}

fn source(name: &str, link: &str, scope: &str) -> Value {
    Value::object([
        ("name", name.into()),
        ("url", link.into()),
        ("scope", scope.into()),
    ])
}

pub fn sources() -> Value {
    Value::object([(
        "sources",
        Value::Array(vec![
            source(
                "NASA Blue Marble",
                "https://science.nasa.gov/earth/earth-observatory/blue-marble-next-generation/base-topography/",
                "Global Earth imagery, July 2004, 5400 × 2700.",
            ),
            source(
                "NASA Earth Observatory and GEBCO",
                "https://science.nasa.gov/earth/earth-observatory/blue-marble-next-generation/topography/",
                "Global Earth land elevation and bathymetry display rasters. Pixel intensities are for display.",
            ),
            source(
                "GLiM",
                "https://doi.org/10.1594/PANGAEA.788537",
                "Dominant global Earth surface lithology at 0.5 degrees.",
            ),
            source(
                "International Commission on Stratigraphy",
                "https://stratigraphy.org/chart/",
                &format!(
                    "International Chronostratigraphic Chart {}. Versioned Earth age intervals and published boundary uncertainty.",
                    timescale::chart().edition()
                ),
            ),
            source(
                data::BOUNDARY_CREDIT,
                "https://doi.org/10.1029/2001GC000252",
                "Present-day Earth plate boundary interpretation.",
            ),
            source(
                "USGS ComCat",
                "https://earthquake.usgs.gov/fdsnws/event/1/",
                "Worldwide query for earthquakes of reported M ≥ 5 in calendar 2025. 2,130 records.",
            ),
            source(
                "NOAA NCEI Significant Volcanic Eruptions",
                "https://www.ncei.noaa.gov/products/natural-hazards/volcanoes",
                "Global historic event compilation represented by 279 unique locations with coordinates.",
            ),
            source(
                "GPlates ZAHIROVIC2022",
                "https://gwsdoc.gplates.org/models/",
                "Two point reconstructions from 0 to 120 Ma sampled every 20 Ma.",
            ),
            source(
                "NASA CGI Moon Kit",
                "https://svs.gsfc.nasa.gov/4720/",
                "Global LRO WAC color mosaic, downsampled display product.",
            ),
            source(
                "USGS Unified Geologic Map of the Moon",
                "https://astrogeology.usgs.gov/search/map/Moon/Geology/Unified_Geologic_Map_of_the_Moon_GIS_v2/",
                "Global 1:5M v2 geologic units and mapped linear features. Unit lookup uses a 0.25° derived display grid.",
            ),
            source(
                "NASA / JPL / USGS Mars image texture",
                "https://science.nasa.gov/3d-resources/mars/",
                "Global Viking-based display mosaic.",
            ),
            source(
                "USGS SIM 3292",
                "https://doi.org/10.3133/sim3292",
                "Global 1:20M geologic units by Tanaka et al. Unit lookup uses a 0.25° derived display grid.",
            ),
            source(
                "NASA / JPL Venus image texture",
                "https://science.nasa.gov/3d-resources/venus/",
                "Global Magellan-based display mosaic.",
            ),
            source(
                "NASA Trek MESSENGER Mercury mosaic",
                "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=mercury",
                "Global MDIS enhanced color overview. Equirectangular tiles at level 2.",
            ),
            source(
                "NASA Trek Dawn Ceres relief",
                "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=ceres",
                "Global DLR color-shaded relief overview. Equirectangular tiles at level 1.",
            ),
            source(
                "NASA Trek Dawn Vesta mosaic",
                "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=vesta",
                "Global DLR true-color overview in Vesta IAU frame. Equirectangular tiles at level 1.",
            ),
            source(
                "USGS / JPL / Caltech Io B mosaic",
                "https://science.nasa.gov/3d-resources/jupiter-io-b/",
                "Galileo and Voyager-based global display image.",
            ),
            source(
                "IAU / USGS Gazetteer of Planetary Nomenclature",
                "https://planetarynames.wr.usgs.gov/GIS_Downloads",
                "14,264 named feature centroids on Moon, Mars, Venus, Mercury, Ceres, Vesta and Io.",
            ),
            source(
                "USGS PHREEQC 3.8.6",
                "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat",
                "Selected aqueous equilibrium and phase constants for calcite and sulfate models.",
            ),
            source(
                "NASA Lunar Sample Compendium · Apollo 15 sample 15555",
                "https://curator.jsc.nasa.gov/lunar/lsc/15555.pdf",
                "Ten measured trace concentrations from one Ryder and Schuraytz INAA column in Table 1c.",
            ),
            source(
                "Haupt et al. · Universität Münster and collaborators",
                "https://doi.org/10.1007/s00410-024-02118-z",
                "Five laboratory mineral–melt coefficient records and reported errors from Table 4.",
            ),
            source(
                "BGS Geology 50K · Leven Schist Formation",
                "https://www.bgs.ac.uk/technologies/web-map-services-wms/web-map-services-geology-50k/",
                "Published 1:50,000 bedrock map query at the Glen Roy field sample location.",
            ),
            source(
                "Dempster, Gilmour and Chung · University of Glasgow",
                "https://doi.org/10.1111/jmg.12467",
                "UGR0 and UGR1 sillimanite thin-section modal measurements and sample locality.",
            ),
            source(
                "Lambert, Holland and Winchester · Durham University XRF",
                "https://doi.org/10.1144/gsjgs.139.1.0071",
                "Published Table 1 mean whole-rock chemistry of Leven Schists from Glen Roy.",
            ),
            source(
                "White et al. · metapelite activity–composition models",
                "https://doi.org/10.1111/jmg.12095",
                "Mn-bearing rock-forming mineral models used by the Glen Roy reference grid and the live whole-rock solver.",
            ),
            source(
                "Forshaw and Pattison · worldwide pelite geochemistry",
                "https://doi.org/10.1130/G50542.1",
                "Published median whole-rock chemistry for the CSV example and regional reference checks.",
            ),
            source(
                "Holland and Powell · Cambridge and Melbourne",
                aluminosilicate::SOURCE,
                "Published thermodynamic data and equations for three Al₂SiO₅ polymorphs.",
            ),
            source(
                "Bohlen, Montana and Kerrick · USGS and UCLA experiments",
                aluminosilicate::CHECK,
                "Piston-cylinder experimental bounds on aluminosilicate phase transitions.",
            ),
            source(
                "COD 9009668",
                "https://www.crystallography.net/cod/9009668.html",
                "Sitepu, O’Connor and Li calcite unit cell deposited in the COD.",
            ),
            source(
                "USGS PHREEQC",
                "https://doi.org/10.3133/tm6A43",
                "Published reference for solution speciation and phase saturation.",
            ),
        ]),
    )])
}

fn value_xyz(value: crate::geometry::Vec3) -> Value {
    Value::Array(vec![value.0.into(), value.1.into(), value.2.into()])
}

fn invoke(atlas: &mut Atlas, name: &str, args: &Value) -> Result<Value, String> {
    if let Some(workflow) = crate::research::WORKFLOWS
        .iter()
        .find(|workflow| workflow.tool == name)
    {
        experiment::fields(args, "scientific tool arguments", &["request"])?;
        let request = experiment::field(args, "request")?;
        let installed = if workflow.needs_packs(request) {
            atlas.load()?.iter().collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        return workflow.run(request, &installed);
    }
    match name {
        "verify_saved_bundle" => {
            experiment::fields(
                args,
                "bundle verification arguments",
                &["path", "pack_paths"],
            )?;
            let path = std::path::Path::new(experiment::label(args, "path")?);
            let supplied;
            let packs = if let Some(paths) = args.get("pack_paths") {
                let paths = experiment::list(paths, "bundle verification packs", 0, 48)?
                    .iter()
                    .map(|p| {
                        p.text()
                            .map(PathBuf::from)
                            .ok_or("Choose atlas pack paths.")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                supplied = packs::open_manifests(&paths)?;
                supplied.iter().collect::<Vec<_>>()
            } else {
                atlas.load().ok().unwrap_or(&[]).iter().collect::<Vec<_>>()
            };
            crate::project::bundle_verify::verify(path, &packs)
        }
        "audit_data_quality" => {
            experiment::fields(
                args,
                "quality tool arguments",
                &["path", "pack_paths", "include_plots"],
            )?;
            let path = std::path::Path::new(experiment::label(args, "path")?);
            let supplied;
            let packs = if let Some(paths) = args.get("pack_paths") {
                let paths = experiment::list(paths, "quality context packs", 0, 48)?
                    .iter()
                    .map(|path| {
                        path.text()
                            .map(PathBuf::from)
                            .ok_or("Choose atlas pack paths.")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                supplied = packs::open_manifests(&paths)?;
                supplied.iter().collect::<Vec<_>>()
            } else {
                atlas.load()?.iter().collect::<Vec<_>>()
            };
            let mut report = crate::qa::audit(path, &packs)?;
            if args.get("include_plots") == Some(&Value::Bool(true)) {
                let plots = crate::qa::plot_files(&report)?;
                if let Value::Object(fields) = &mut report {
                    fields.insert(
                        "plots".into(),
                        Value::object(plots.into_iter().map(|(name, svg)| (name, svg.into()))),
                    );
                }
            }
            Ok(report)
        }
        "sniff_data_file" | "verify_ingest_pack" => {
            experiment::fields(args, "ingest tool arguments", &["path"])?;
            let path = std::path::Path::new(experiment::label(args, "path")?);
            if name == "sniff_data_file" {
                crate::ingest::sniff(path)
            } else {
                crate::ingest::verify(path)
            }
        }
        "preview_ingest_mapping" | "create_ingest_pack" => {
            let creating = name == "create_ingest_pack";
            let fields: &[_] = if creating {
                &["path", "recipe", "destination"]
            } else {
                &["path", "recipe"]
            };
            experiment::fields(args, "mapping tool arguments", fields)?;
            let path = std::path::Path::new(experiment::label(args, "path")?);
            let recipe = experiment::field(args, "recipe")?;
            if creating {
                let destination = std::path::Path::new(experiment::label(args, "destination")?);
                crate::ingest::create(path, recipe, destination)
            } else {
                crate::ingest::preview(path, recipe, 20)
            }
        }
        "extract_external_data" => {
            experiment::fields(
                args,
                "external data extraction arguments",
                &[
                    "mode",
                    "path",
                    "table",
                    "limit",
                    "variable",
                    "first_row",
                    "last_row",
                    "sheets",
                    "dbf_path",
                    "prj_path",
                    "connection_env",
                    "target",
                    "destination",
                    "units",
                    "datum",
                    "quantity",
                    "band",
                    "reproject",
                ],
            )?;
            let cli_args = crate::ingest::companion::mcp_extract_args(args)?;
            crate::ingest::companion::extract_for_mcp(&cli_args)
        }
        "fetch_remote_dataset" => {
            if let Some(approve) = args.get("approve_sha256") {
                let approve_str = approve
                    .text()
                    .ok_or("approve_sha256 must be a 64-character hex SHA-256 string.")?;
                crate::ingest::companion::fetch_execute(args, approve_str)
            } else {
                crate::ingest::companion::fetch_preview(args)
            }
        }
        "run_live_gibbs" => crate::gibbs::run(experiment::field(args, "experiment")?),
        "run_paleobio_analysis" => {
            let installed: Vec<_> = atlas.load()?.iter().collect();
            crate::stratigraphy::paleobio::run(experiment::field(args, "request")?, &installed)
        }
        "run_geochron_summary" | "run_luhf_evolution" => {
            use crate::geochronology;
            let weighted = name == "run_geochron_summary";
            if let Some(request) = args.get("request") {
                if args.get("pack_id").is_some()
                    || args.get("layer").is_some()
                    || args.get("filter").is_some()
                {
                    return Err(
                        "Supply a measurement request or an installed pack and layer.".into(),
                    );
                }
                return if weighted {
                    geochronology::weighted(request)
                } else {
                    geochronology::luhf(request)
                };
            }
            let pack = atlas.requested_pack(args, "geochronology pack")?;
            let layer = experiment::label(args, "layer")?;
            if weighted {
                let empty = Value::object([]);
                geochronology::summary(pack, layer, args.get("filter").unwrap_or(&empty))
            } else {
                geochronology::luhf_pack(pack, layer)
            }
        }
        "compare_age_distributions" => {
            crate::geochronology::compare(experiment::field(args, "request")?)
        }
        "run_upb_concordia" => crate::geochronology::concordia(experiment::field(args, "request")?),
        "list_sources" => Ok(sources()),
        "list_atlas_catalog" => Ok(Value::object([("packs", packs::catalog::metadata())])),
        "list_geology_sources" => Ok(Value::object([(
            "sources",
            packs::catalog::database_metadata(),
        )])),
        "researcher_inventory" => Ok(Value::object([(
            "researchers",
            packs::literature::researchers(args.get("query").and_then(Value::text)),
        )])),
        "literature_dataset_inventory" => Ok(Value::object([(
            "datasets",
            packs::literature::datasets(args.get("query").and_then(Value::text)),
        )])),
        "read_toluca_assays" => {
            crate::toluca_mixing::report(args.get("sample_id").and_then(Value::text))
        }
        "run_toluca_assay_mixing" => {
            let request = args
                .get("experiment")
                .cloned()
                .unwrap_or_else(|| crate::toluca_mixing::preset("AN160", "RAM452"));
            crate::toluca_mixing::run(&request)
        }
        "earth_timescale" => {
            let age = args
                .get("age_ma")
                .map(|_| experiment::number(args, "age_ma"))
                .transpose()?;
            timescale::chart().report(age)
        }
        "list_atlas_packs" => atlas.metadata(),
        "verify_atlas_pack" => {
            let pack = atlas.requested_pack(args, "atlas pack")?;
            if let Some(preset) = args.get("preset") {
                let id = preset.text().ok_or("preset must be a catalog pack ID.")?;
                packs::catalog::preset(id)?.check(pack)?;
            }
            pack.verify()
        }
        "read_terrain_profile" => {
            let pack = atlas.requested_pack(args, "atlas pack")?;
            let layer = pack.layer(experiment::label(args, "layer")?)?;
            let start = experiment::Coordinate {
                lat: experiment::number(args, "start_latitude")?,
                lon: experiment::number(args, "start_longitude")?,
            };
            let end = experiment::Coordinate {
                lat: experiment::number(args, "end_latitude")?,
                lon: experiment::number(args, "end_longitude")?,
            };
            let count = args
                .get("samples")
                .and_then(Value::u64)
                .filter(|count| (2..=20_000).contains(count))
                .ok_or("Choose a whole-number sample count between 2 and 20,000.")?;
            let profile = packs::profile::Profile::sample(pack, layer, start, end, count as usize)?;
            Ok(Value::object([("csv", profile.csv().into())]))
        }
        "list_project_assays" | "open_project" | "migrate_project" | "export_project_transect" => {
            use crate::project::{self, transect_csv};
            let installed = atlas.load()?.iter().collect::<Vec<_>>();
            match name {
                "list_project_assays" => {
                    Ok(Value::object([("assays", project::assays(&installed)?)]))
                }
                "open_project" => project::reopen(experiment::field(args, "project")?, &installed),
                "migrate_project" => {
                    project::migrate(experiment::field(args, "project")?, &installed)
                }
                _ => {
                    let name = args
                        .get("table")
                        .map(|_| experiment::label(args, "table"))
                        .transpose()?
                        .unwrap_or("trajectory");
                    let csv = transect_csv::export(
                        experiment::field(args, "project")?,
                        &installed,
                        transect_csv::Table::parse(name)?,
                    )?;
                    Ok(Value::object([("table", name.into()), ("csv", csv.into())]))
                }
            }
        }
        "read_subsurface_section" => {
            let pack = atlas.requested_pack(args, "Earth borehole pack")?;
            let layer = experiment::label(args, "layer")?;
            Ok(packs::subsurface::Section::read(pack, layer, args)?.report())
        }
        "read_atlas_feature" => {
            let pack = atlas.requested_pack(args, "atlas pack")?;
            let id = args
                .get("feature_id")
                .and_then(Value::u64)
                .and_then(|id| u32::try_from(id).ok())
                .ok_or("feature_id must be an unsigned 32-bit integer.")?;
            pack.feature(experiment::label(args, "layer")?, id)
        }
        "read_paper_evidence" => {
            let saved = experiment::field(args, "project")?;
            let packs = atlas.load()?.iter().collect::<Vec<_>>();
            let radius = args
                .get("radius_km")
                .map(|_| experiment::number(args, "radius_km"))
                .transpose()?
                .unwrap_or(crate::project::paper_evidence::DEFAULT_RADIUS_KM);
            crate::project::paper_evidence::build(saved, &packs, radius)
        }
        "read_analysis_paper_evidence" => {
            let saved = experiment::field(args, "receipt")?;
            let packs = atlas.load()?.iter().collect::<Vec<_>>();
            if experiment::label(saved, "format")? == crate::project::study::COMPARISON {
                crate::project::paper_evidence::comparison(saved, &packs)
            } else {
                crate::project::paper_evidence::analysis(saved, &packs)
            }
        }
        "read_study_observations"
        | "analyze_study_observations"
        | "run_coupled_cooling_ages"
        | "preview_study_run"
        | "execute_study_run"
        | "replay_study_run" => {
            use crate::project::study;
            let packs = atlas.load()?.iter().collect::<Vec<_>>();
            match name {
                "read_study_observations" => study::read(args, &packs),
                "analyze_study_observations" => study::analyze(
                    experiment::field(args, "observations")?,
                    experiment::field(args, "assumptions")?,
                    &packs,
                ),
                "run_coupled_cooling_ages" => study::orogenic(
                    experiment::field(args, "project")?,
                    experiment::field(args, "observations")?,
                    &packs,
                ),
                "preview_study_run" => {
                    let project = experiment::field(args, "project")?;
                    if let Some(suite) = args.get("suite") {
                        experiment::fields(
                            args,
                            "Study hypothesis preview",
                            &["project", "suite"],
                        )?;
                        return study::preview_suite(project, suite, &packs);
                    }
                    match (
                        args.get("water_g_per_100g_dry"),
                        args.get("parameter"),
                        args.get("proposed"),
                    ) {
                        (Some(_), None, None) => study::approval_preview(
                            project,
                            experiment::number(args, "water_g_per_100g_dry")?,
                            &packs,
                        ),
                        (None, Some(_), Some(_)) => study::approval_preview_for(
                            project,
                            experiment::label(args, "parameter")?,
                            experiment::number(args, "proposed")?,
                            &packs,
                        ),
                        _ => Err(
                            "Provide water_g_per_100g_dry or the parameter and proposed pair."
                                .into(),
                        ),
                    }
                }
                "execute_study_run" => study::execute(
                    experiment::field(args, "project")?,
                    experiment::field(args, "plan")?,
                    experiment::label(args, "approved_plan_sha256")?,
                    &packs,
                ),
                _ => study::replay(experiment::field(args, "receipt")?, &packs),
            }
        }
        "reconstruct_plate_points" => {
            let pack = atlas.requested_pack(args, "Earth plate pack")?;
            let request = Value::object([
                ("format", packs::plate_model::REQUEST_FORMAT.into()),
                (
                    "points",
                    args.get("points").ok_or("Provide plate points.")?.clone(),
                ),
            ]);
            pack.reconstruction_model()?
                .reconstruct(&request, pack.content_pin()?)
        }
        "read_plate_topology" => {
            let pack = atlas.requested_pack(args, "Earth plate pack")?;
            let age = packs::plate_model::integer(args, "age_ma")?;
            let geometry = match args.get("include_geometry") {
                None => false,
                Some(Value::Bool(geometry)) => *geometry,
                _ => return Err("include_geometry must be a boolean.".into()),
            };
            pack.reconstruction_model()?
                .topology_report(age, geometry, pack.content_pin()?)
        }
        "read_plate_kinematics" => {
            let pack = atlas.requested_pack(args, "Earth plate pack")?;
            let request = Value::object([("points", experiment::field(args, "points")?.clone())]);
            pack.reconstruction_model()?
                .kinematics(&request, pack.content_pin()?)
        }
        "inspect_atlas_packs" => {
            let body = body_arg(args)?;
            let latitude = args
                .get("latitude")
                .and_then(Value::number)
                .ok_or("Provide numeric latitude.")?;
            let longitude = args
                .get("longitude")
                .and_then(Value::number)
                .ok_or("Provide numeric longitude.")?;
            if !packs::valid_coordinate(latitude, longitude) {
                return Err("Use latitude ±90° and east longitude ±180°.".into());
            }
            Ok(Value::object([(
                "packs",
                Value::Array(
                    atlas
                        .load()?
                        .iter()
                        .filter(|p| p.body == body)
                        .map(|p| p.inspect(latitude, longitude))
                        .collect::<Result<_, _>>()?,
                ),
            )]))
        }
        "reference_case" => Ok(scenario_fields(Scenario::default())),
        "reference_experiment" => parse(experiment::EXAMPLE),
        "reference_sulfate_experiment" => parse(sulfate::EXAMPLE),
        "reference_trace_petrology_experiment" => parse(petrology::EXAMPLE),
        "reference_metamorphic_path" => parse(metamorphic::EXAMPLE),
        "reference_whole_rock_path" => parse(whole_rock::EXAMPLE),
        "reference_metapelite_path" => parse(metapelite::EXAMPLE),
        "reference_metabasite_path" => {
            let bulk = args
                .get("bulk_reference")
                .map(|_| experiment::label(args, "bulk_reference"))
                .transpose()?;
            parse(metabasite::reference(bulk)?)
        }
        "run_calcite_experiment" => invoke_experiment(atlas, args, experiment::run_calcite),
        "run_sulfate_experiment" => invoke_experiment(atlas, args, sulfate::run),
        "run_trace_petrology_experiment" => invoke_experiment(atlas, args, petrology::run),
        "run_metamorphic_path" => invoke_experiment(atlas, args, metamorphic::run),
        "run_whole_rock_path" => invoke_experiment(atlas, args, whole_rock::run),
        "run_metapelite_path" => invoke_experiment(atlas, args, metapelite::run),
        "run_coupled_transect" => invoke_experiment(atlas, args, |request, packs| {
            metapelite::coupled::run(request, packs, metapelite::select_model(request, None)?)
        }),
        "sample_phase_diagram" => {
            let request = experiment::field(args, "experiment")?;
            let adaptive = match args.get("adaptive") {
                None => false,
                Some(Value::Bool(value)) => *value,
                _ => return Err("adaptive must be a boolean.".into()),
            };
            metapelite::diagram::run(request, &experiment_packs(atlas, request)?, adaptive.into())
        }
        "run_metabasite_path" => invoke_experiment(atlas, args, metabasite::run),
        "simulate_calcite" => {
            let run = simulate(parse_scenario(args)?, 81).map_err(|e| e.to_string())?;
            Ok(run_json(&run))
        }
        "lookup_earth_lithology" | "lookup_map_unit" => {
            let coordinate = |key, low, high| {
                args.get(key)
                    .and_then(Value::number)
                    .filter(|value| (low..=high).contains(value))
                    .ok_or_else(|| format!("{key} must be between {low} and {high}."))
            };
            let latitude = coordinate("latitude", -90.0, 90.0)?;
            let longitude = coordinate("longitude", -180.0, 180.0)?;
            let body = if name == "lookup_map_unit" {
                body_arg(args)?
            } else {
                Body::Earth
            };
            if body != Body::Earth {
                let map = body.geology().ok_or_else(|| {
                    format!("{} has no bundled geological unit layer.", body.name())
                })?;
                let unit = map.at(latitude, longitude);
                return Ok(Value::object([
                    ("body", body.name().into()),
                    ("latitude", latitude.into()),
                    ("longitude", longitude.into()),
                    ("unit", unit.map_or(Value::Null, |u| u.code.into())),
                    ("description", unit.map_or(Value::Null, |u| u.name.into())),
                    ("cell_size_degrees", 0.25.into()),
                    ("source", body.geologic_credit().into()),
                ]));
            }
            let rock = ROCK_CLASSES[data::lithology(latitude, longitude) as usize];
            Ok(Value::object([
                ("body", body.name().into()),
                ("latitude", latitude.into()),
                ("longitude", longitude.into()),
                ("lithology", rock.into()),
                ("cell_size_degrees", 0.5.into()),
                ("source", "https://doi.org/10.1594/PANGAEA.788537".into()),
            ]))
        }
        "find_places" => {
            let body = body_arg(args)?;
            let query = args
                .get("query")
                .and_then(Value::text)
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if query.is_empty() {
                return Err("Enter a place name.".into());
            }
            let places = data::sites()
                .into_iter()
                .filter(|s| s.body == body && s.name.to_lowercase().contains(&query))
                .take(50)
                .map(|s| {
                    Value::object([
                        ("name", s.name.into()),
                        ("latitude", s.latitude.into()),
                        ("longitude", s.longitude.into()),
                        ("kind", s.kind.into()),
                        ("source", s.source.into()),
                        ("url", s.url.into()),
                    ])
                })
                .collect();
            Ok(Value::object([
                ("body", body.name().into()),
                ("matches", Value::Array(places)),
            ]))
        }
        "inspect_calcite" => {
            let crystal = Crystal::calcite()?;
            Ok(Value::object([
                ("cod_id", "9009668".into()),
                (
                    "cell_angstroms",
                    Value::Array(crystal.axes.into_iter().map(value_xyz).collect()),
                ),
                (
                    "sites",
                    Value::Array(
                        crystal
                            .atoms
                            .iter()
                            .map(|a| {
                                Value::object([
                                    ("element", a.element.symbol().into()),
                                    ("fractional", value_xyz(a.fractional)),
                                    ("angstroms", value_xyz(a.position)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]))
        }
        _ => Err(format!("No tool named {name}.")),
    }
}

fn invoke_experiment(
    atlas: &mut Atlas,
    args: &Value,
    run: fn(&Value, &[&Pack]) -> Result<Value, String>,
) -> Result<Value, String> {
    let request = args
        .get("experiment")
        .ok_or("Provide an experiment object.")?;
    run(request, &experiment_packs(atlas, request)?)
}

fn experiment_packs<'a>(atlas: &'a mut Atlas, request: &Value) -> Result<Vec<&'a Pack>, String> {
    if experiment::needs_packs(request) {
        Ok(atlas.load()?.iter().collect())
    } else {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct Atlas {
    paths: Vec<PathBuf>,
    packs: Vec<Pack>,
}

impl Atlas {
    fn load(&mut self) -> Result<&[Pack], String> {
        let paths = packs::configured_manifests()?;
        if self.paths != paths
            || !self
                .packs
                .iter()
                .zip(&paths)
                .all(|(pack, path)| pack.is_current(path))
        {
            self.packs = packs::open_manifests(&paths)?;
            self.paths = paths;
        }
        Ok(&self.packs)
    }

    fn metadata(&mut self) -> Result<Value, String> {
        Ok(Value::object([(
            "packs",
            Value::Array(self.load()?.iter().map(Pack::summary).collect()),
        )]))
    }

    fn requested_pack(&mut self, args: &Value, kind: &str) -> Result<&Pack, String> {
        let (id, version) = (
            experiment::label(args, "pack_id")?,
            experiment::label(args, "version")?,
        );
        let mut candidates = self
            .load()?
            .iter()
            .filter(|pack| pack.id == id && pack.version == version);
        let pack = candidates
            .next()
            .ok_or_else(|| format!("Register {kind} {id} version {version}."))?;
        if candidates.next().is_some() {
            return Err(format!(
                "More than one pack matches {id} version {version}."
            ));
        }
        Ok(pack)
    }
}

fn body_arg(args: &Value) -> Result<Body, String> {
    let name = args
        .get("body")
        .and_then(Value::text)
        .ok_or("Provide a body name.")?;
    Body::ALL
        .into_iter()
        .find(|b| name.eq_ignore_ascii_case(b.name()))
        .ok_or_else(|| format!("Unknown atlas body {name}."))
}

fn error(id: Value, code: f64, message: &str) -> Value {
    Value::object([
        ("jsonrpc", "2.0".into()),
        ("id", id),
        (
            "error",
            Value::object([("code", code.into()), ("message", message.into())]),
        ),
    ])
}

fn result(id: Value, response: Value) -> Value {
    Value::object([("jsonrpc", "2.0".into()), ("id", id), ("result", response)])
}

fn content(value: Result<Value, String>) -> Value {
    match value {
        Ok(value) => {
            let text = value.encode();
            Value::object([
                (
                    "content",
                    Value::Array(vec![Value::object([
                        ("type", "text".into()),
                        ("text", text.into()),
                    ])]),
                ),
                ("structuredContent", value),
            ])
        }
        Err(message) => Value::object([
            (
                "content",
                Value::Array(vec![Value::object([
                    ("type", "text".into()),
                    ("text", message.into()),
                ])]),
            ),
            ("isError", Value::Bool(true)),
        ]),
    }
}

const SOURCES_URI: &str = "palikoi://sources";
const PACKS_URI: &str = "palikoi://packs";
const EXAMPLES: &[(&str, &str, &str)] = &[
    (
        "palikoi://examples/calcite",
        "Calcite comparison",
        experiment::EXAMPLE,
    ),
    (
        "palikoi://examples/sulfate",
        "Sulfate mixing",
        sulfate::EXAMPLE,
    ),
    (
        "palikoi://examples/metapelite",
        "Metapelite equilibrium",
        metapelite::EXAMPLE,
    ),
    (
        "palikoi://examples/metabasite",
        "Metabasite path",
        metabasite::EXAMPLE,
    ),
    (
        "palikoi://examples/igneous-gibbs-georoc",
        "Live igneous equilibrium for a GEOROC assay",
        include_str!("../examples/igneous-gibbs-georoc.json"),
    ),
    (
        "palikoi://examples/igneous-gibbs-toluca",
        "Live igneous equilibrium for Nevado de Toluca AN160",
        include_str!("../examples/igneous-gibbs-toluca.json"),
    ),
    (
        "palikoi://examples/igneous-gibbs-apollo-15555",
        "Live igneous equilibrium for Apollo 15555",
        include_str!("../examples/igneous-gibbs-apollo-15555.json"),
    ),
    (
        "palikoi://examples/igneous-gibbs-jake-m",
        "Live igneous equilibrium for Gale crater Jake_M",
        include_str!("../examples/igneous-gibbs-jake-m.json"),
    ),
    (
        "palikoi://examples/geochron-weighted",
        "Weighted age control",
        include_str!("../examples/geochron-weighted.json"),
    ),
    (
        "palikoi://examples/geochron-compare",
        "Detrital provenance control",
        include_str!("../examples/geochron-compare.json"),
    ),
    (
        "palikoi://examples/geochron-concordia",
        "U–Pb concordia control",
        include_str!("../examples/geochron-concordia.json"),
    ),
    (
        "palikoi://examples/geochron-luhf",
        "Lu–Hf evolution control",
        include_str!("../examples/geochron-luhf.json"),
    ),
];

fn resource_list() -> Value {
    let descriptions = [
        (SOURCES_URI, "Bundled scientific source manifest"),
        (PACKS_URI, "Registered atlas packs"),
    ];
    let entries = descriptions
        .into_iter()
        .chain(EXAMPLES.iter().map(|(uri, name, _)| (*uri, *name)))
        .map(|(uri, name)| {
            Value::object([
                ("uri", uri.into()),
                ("name", name.into()),
                ("mimeType", "application/json".into()),
            ])
        })
        .collect();
    Value::object([("resources", Value::Array(entries))])
}

struct Server {
    atlas: Atlas,
    protocol: &'static str,
}

impl Server {
    fn respond(&mut self, request: Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let Some(method) = request
            .get("method")
            .and_then(Value::text)
            .filter(|_| request.get("jsonrpc").and_then(Value::text) == Some("2.0"))
        else {
            return Some(error(
                id.unwrap_or(Value::Null),
                -32600.0,
                "Invalid JSON-RPC request.",
            ));
        };
        let id = id?;
        let params = request.get("params");
        let response = match method {
            "initialize" => {
                self.protocol = match params
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(Value::text)
                {
                    Some(LEGACY_PROTOCOL) => LEGACY_PROTOCOL,
                    Some("2025-06-18") => "2025-06-18",
                    _ => PROTOCOL,
                };
                Value::object([
                    ("protocolVersion", self.protocol.into()),
                    (
                        "capabilities",
                        Value::object([
                            (
                                "tools",
                                Value::object([("listChanged", Value::Bool(false))]),
                            ),
                            ("resources", Value::object([])),
                            (
                                "prompts",
                                Value::object([("listChanged", Value::Bool(false))]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Value::object([
                            ("name", env!("CARGO_PKG_NAME").into()),
                            ("version", env!("CARGO_PKG_VERSION").into()),
                        ]),
                    ),
                ])
            }
            "ping" => Value::object([]),
            "prompts/list" => entrypoints::prompts(),
            "prompts/get" => {
                let Some(params) = params else {
                    return Some(error(id, -32602.0, "A prompt name is required."));
                };
                match entrypoints::prompt(params) {
                    Ok(prompt) => prompt,
                    Err(message) => return Some(error(id, -32602.0, &message)),
                }
            }
            "tools/list" => tool_list(self.protocol),
            "tools/call" => {
                let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::text) else {
                    return Some(error(id, -32602.0, "A tool name is required."));
                };
                let empty = Value::object([]);
                let args = params.and_then(|p| p.get("arguments")).unwrap_or(&empty);
                if !matches!(args, Value::Object(_)) {
                    return Some(error(id, -32602.0, "Tool arguments must be an object."));
                }
                content(invoke(&mut self.atlas, name, args))
            }
            "resources/list" => resource_list(),
            "resources/templates/list" => entrypoints::templates(),
            "resources/read" => {
                let Some(uri) = params.and_then(|p| p.get("uri")).and_then(Value::text) else {
                    return Some(error(id, -32602.0, "A resource URI is required."));
                };
                let text = match uri {
                    SOURCES_URI => sources().encode(),
                    PACKS_URI => match self.atlas.metadata() {
                        Ok(value) => value.encode(),
                        Err(message) => return Some(error(id, -32603.0, &message)),
                    },
                    _ => match EXAMPLES.iter().find(|(candidate, _, _)| *candidate == uri) {
                        Some((_, _, example)) => (*example).to_owned(),
                        None => match entrypoints::resource(&mut self.atlas, uri) {
                            Ok(resource) => resource.encode(),
                            Err(message) => return Some(error(id, -32002.0, &message)),
                        },
                    },
                };
                Value::object([(
                    "contents",
                    Value::Array(vec![Value::object([
                        ("uri", uri.into()),
                        ("mimeType", "application/json".into()),
                        ("text", text.into()),
                    ])]),
                )])
            }
            _ => return Some(error(id, -32601.0, "Unsupported method.")),
        };
        Some(result(id, response))
    }
}

fn serve_io(mut input: impl BufRead, mut output: impl Write, limit: usize) -> io::Result<()> {
    let mut server = Server {
        atlas: Atlas::default(),
        protocol: PROTOCOL,
    };
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut input)
            .take((limit + 2) as u64)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        let newline = line.last() == Some(&b'\n');
        if newline {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        let response = if line.len() > limit {
            if !newline {
                input.skip_until(b'\n')?;
            }
            Some(error(
                Value::Null,
                -32700.0,
                &format!("MCP request exceeds {limit} bytes."),
            ))
        } else {
            match std::str::from_utf8(&line) {
                Ok(text) if text.trim().is_empty() => continue,
                Ok(text) => match parse(text) {
                    Ok(message) => {
                        let token = entrypoints::progress_token(&message);
                        if let Some(token) = &token {
                            writeln!(
                                output,
                                "{}",
                                entrypoints::progress(token, 1.0, "Calculation started").encode()
                            )?;
                            output.flush()?;
                        }
                        let response = server.respond(message);
                        if let (Some(token), Some(response)) = (&token, &response)
                            && response.get("result").is_some_and(|result| {
                                result.get("isError") != Some(&Value::Bool(true))
                            })
                        {
                            writeln!(
                                output,
                                "{}",
                                entrypoints::progress(token, 2.0, "Result ready").encode()
                            )?;
                        }
                        response
                    }
                    Err(e) => Some(error(Value::Null, -32700.0, &e)),
                },
                Err(_) => Some(error(Value::Null, -32700.0, "MCP requests must be UTF-8.")),
            }
        };
        if let Some(message) = response {
            writeln!(output, "{}", message.encode())?;
            output.flush()?;
        }
    }
    Ok(())
}

pub fn serve() -> io::Result<()> {
    serve_io(io::stdin().lock(), io::stdout().lock(), MAX_REQUEST_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_and_invalid_lines_do_not_end_the_session() {
        let mut input = vec![b'a'; 417];
        input.extend_from_slice(b"\n\xff\n");
        input.extend_from_slice(br#"{"jsonrpc":"2.0","id":18446744073709551615,"method":"ping"}"#);
        let mut output = Vec::new();
        serve_io(input.as_slice(), &mut output, 64).unwrap();
        let replies: Vec<_> = std::str::from_utf8(&output).unwrap().lines().collect();
        assert_eq!(replies.len(), 3);
        assert!(replies[0].contains("exceeds 64 bytes"));
        assert!(replies[1].contains("UTF-8"));
        assert_eq!(
            replies[2],
            r#"{"id":18446744073709551615,"jsonrpc":"2.0","result":{}}"#
        );
    }
}
