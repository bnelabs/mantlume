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
use std::io::{self, BufRead, Write};
use std::sync::OnceLock;

const PROTOCOL: &str = "2025-11-25";

fn tool(name: &str, description: &str, schema: Value) -> Value {
    Value::object([
        ("name", name.into()),
        ("description", description.into()),
        ("inputSchema", schema),
    ])
}

fn schema(properties: Value) -> Value {
    Value::object([
        ("type", "object".into()),
        ("properties", properties),
        ("additionalProperties", Value::Bool(false)),
    ])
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
    let required = ["pack_id", "version"]
        .into_iter()
        .chain(keys.iter().copied())
        .map(Value::from)
        .collect();
    Value::object([
        ("type", "object".into()),
        ("properties", properties),
        ("additionalProperties", Value::Bool(false)),
        ("required", Value::Array(required)),
    ])
}

fn tool_list() -> Value {
    let numeric =
        |doc: &str| Value::object([("type", "number".into()), ("description", doc.into())]);
    let params = PARAMETERS
        .iter()
        .map(|(name, desc, _)| ((*name).into(), numeric(desc)))
        .collect();
    Value::object([("tools", Value::Array(vec![
        tool("list_sources", "List offline scientific layers with publisher links and scope.", schema(Value::object([]))),
        tool("list_atlas_packs", "List the locally registered offline packs and their layer provenance.", schema(Value::object([]))),
        tool("list_atlas_catalog", "List curated offline packs, their survey or terrain coverage and their source and acquisition links.", schema(Value::object([]))),
        tool("list_geology_sources", "List public geology and mission data catalogs with coverage, record levels, metadata and import options.", schema(Value::object([]))),
        tool("researcher_inventory", "Search the frozen Earth and planetary researcher inventory by name, subfield, identifier or rank:N.", schema(Value::object([
            ("query", Value::object([("type", "string".into())])),
        ]))),
        tool("literature_dataset_inventory", "Search publisher-listed dataset DOIs, names, creators, terms and the verified model-use status.", schema(Value::object([
            ("query", Value::object([("type", "string".into())])),
        ]))),
        tool("read_toluca_assays", "Read the cited PANGAEA whole-rock assay rows and original units.", schema(Value::object([
            ("sample_id", Value::object([("type", "string".into())])),
        ]))),
        tool("run_toluca_assay_mixing", "Simulate conservative mixing of two published Toluca whole-rock assays using a fraction between zero and one for the second specimen.", experiment_args(example_schema(crate::toluca_mixing::FORMAT, "reference_toluca_assay_mixing", &[("first_sample", "string"), ("second_sample", "string"), ("mass_fractions_of_second", "array")], &[]))),
        tool("read_subsurface_section", "Project installed Earth boreholes along a finite section. Returns source records, reported index lengths or logged runs, and content digests.", pack_schema([
            ("layer", Value::object([("type", "string".into())])),
            ("start_latitude", numeric("Start latitude in degrees.")),
            ("start_longitude", numeric("Start east longitude in degrees.")),
            ("end_latitude", numeric("End latitude in degrees.")),
            ("end_longitude", numeric("End east longitude in degrees.")),
            ("max_offset_m", numeric("Maximum absolute cross-track distance in metres.")),
        ], &["layer", "start_latitude", "start_longitude", "end_latitude", "end_longitude", "max_offset_m"])),
        tool("read_atlas_feature", "Read the stored source attributes of one vector feature by original numeric ID.", pack_schema([
            ("layer", Value::object([("type", "string".into())])),
            ("feature_id", Value::object([("type", "integer".into())])),
        ], &["layer", "feature_id"])),
        tool("read_paper_evidence", "Replay a saved project against installed packs and return the pinned study, local area records, citations, equations and scientific tables.", schema(Value::object([
            ("project", Value::object([("type", "object".into())])),
            ("radius_km", numeric("Search radius for area point records in kilometres. The default is 25, with a supported range from 0.1 to 500.")),
        ]))),
        tool("read_study_observations", "Inspect local source records by layer at a map anchor. Includes proximity, original units, uncertainty and coverage gaps.", schema(Value::object([
            ("body", Value::object([("type", "string".into())])),
            ("site", Value::object([
                ("type", "object".into()),
                ("properties", Value::object([
                    ("latitude", numeric("Latitude in degrees.")),
                    ("longitude", numeric("East longitude in degrees.")),
                ])),
                ("required", Value::Array(vec!["latitude".into(), "longitude".into()])),
                ("additionalProperties", Value::Bool(false)),
            ])),
            ("radius_km", numeric("Point search radius in kilometres. Defaults to 25.")),
        ]))),
        tool("preview_study_run", "Prepare the observed input mapping and one water assumption for a saved coupled transect. Returns a plan and its approval digest.", schema(Value::object([
            ("project", Value::object([("type", "object".into())])),
            ("water_g_per_100g_dry", numeric("Proposed retained water in grams per 100 grams of dry oxides.")),
        ]))),
        tool("execute_study_run", "Run one coupled transect sensitivity only after the user approves the exact preview digest. Returns both projects and the cited comparison.", schema(Value::object([
            ("project", Value::object([("type", "object".into())])),
            ("plan", Value::object([("type", "object".into())])),
            ("approved_plan_sha256", Value::object([("type", "string".into())])),
        ]))),
        tool("replay_study_run", "Reopen a saved study receipt against its pinned packs and recompute the comparison.", schema(Value::object([
            ("receipt", Value::object([("type", "object".into())])),
        ]))),
        tool("reconstruct_plate_points", "Reconstruct present-day Earth coordinates with explicit plate IDs and ages in Ma. Returns the frame, model digest and rotation chain for each point.", pack_schema([
            ("points", Value::object([
                ("type", "array".into()),
                ("items", Value::object([
                    ("type", "object".into()),
                    ("properties", Value::object([
                        ("latitude", numeric("Present-day latitude in degrees.")),
                        ("longitude", numeric("Present-day east longitude in degrees.")),
                        ("age_ma", numeric("Millions of years before present.")),
                        ("plate_id", Value::object([("type", "integer".into())])),
                    ])),
                    ("required", Value::Array(["latitude", "longitude", "age_ma", "plate_id"].into_iter().map(Value::from).collect())),
                ])),
            ])),
        ], &["points"])),
        tool("read_plate_topology", "Read a pinned whole-Ma Earth topology. Returns typed boundary and deformation-network counts and optional geometry.", pack_schema([
            ("age_ma", Value::object([("type", "integer".into())])),
            ("include_geometry", Value::object([("type", "boolean".into())])),
        ], &["age_ma"])),
        tool("earth_timescale", "Read the versioned Earth geological timescale or find the published intervals for an age.", schema(Value::object([
            ("age_ma", numeric("Optional age in millions of years before present. Omit it to get the full chart.")),
        ]))),
        tool("inspect_atlas_packs", "Read exact polygon attributes, nearby line or point records, and numerical grid samples from installed packs.", schema(Value::object([
            ("body", Value::object([("type", "string".into()), ("description", "Name of the atlas body.".into())])),
            ("latitude", numeric("Geographic or planetocentric latitude in degrees.")),
            ("longitude", numeric("Longitude in degrees east.")),
        ]))),
        tool("lookup_earth_lithology", "Read the GLiM class for a terrestrial coordinate in the generalized 0.5 degree land raster.", schema(Value::object([
            ("latitude", numeric("Geographic latitude in degrees.")),
            ("longitude", numeric("Longitude in degrees east.")),
        ]))),
        tool("lookup_map_unit", "Inspect an offline geology layer for Earth, Moon or Mars using latitude and east longitude.", schema(Value::object([
            ("body", Value::object([("type", "string".into()), ("description", "Earth, Moon or Mars.".into())])),
            ("latitude", numeric("Geographic or planetocentric latitude in degrees.")),
            ("longitude", numeric("Longitude in degrees east.")),
        ]))),
        tool("find_places", "Search offline named features and significant volcano locations by name.", schema(Value::object([
            ("body", Value::object([("type", "string".into()), ("description", "Select an atlas body.".into())])),
            ("query", Value::object([("type", "string".into()), ("description", "Case-insensitive place name or substring. Returns up to 50 matches.".into())])),
        ]))),
        tool("reference_case", "Read the complete default calcite scenario and input conventions.", schema(Value::object([]))),
        tool("reference_experiment", "Return a complete temperature-comparison experiment that can be edited and passed to run_calcite_experiment.", schema(Value::object([]))),
        tool("reference_sulfate_experiment", "Return editable water-mixing and sulfate equilibrium cases.", schema(Value::object([]))),
        tool("reference_trace_petrology_experiment", "Return the Apollo 15 trace chemistry and experimental mineral–melt partition example.", schema(Value::object([]))),
        tool("reference_metamorphic_path", "Return the mapped Leven Schist Formation path at Glen Roy with a measured modal sample and editable tectonic inputs.", schema(Value::object([]))),
        tool("reference_whole_rock_path", "Return the Glen Roy whole-rock XRF scenario with an editable tectonic pressure–temperature path.", schema(Value::object([]))),
        tool("reference_metapelite_path", "Return an editable whole-rock assay and P–T path with water and iron oxidation controls.", schema(Value::object([]))),
        tool("reference_metabasite_path", "Return the Acebuches reference or the 16LZWX2 held-out experimental capsule waypoints.", schema(Value::object([
            ("bulk_reference", Value::object([
                ("type", "string".into()),
                ("description", "Either acebuches-amphibolite (default) or eastern-himalaya-16lzwx2.".into()),
            ])),
        ]))),
        tool("simulate_calcite", "Integrate a buffered calcite trajectory at 25 degrees Celsius. Uses a fixed pH and ionic strength and returns molal concentrations.", schema(Value::Object(params))),
        tool("run_calcite_experiment", "Compare local water–calcite runs with temperature and optional version-pinned Earth atlas evidence.", experiment_args(experiment_input_schema())),
        tool("run_sulfate_experiment", "Solve aqueous sulfate equilibrium with gypsum, anhydrite, barite and celestite.", experiment_args(example_schema(sulfate::FORMAT, "reference_sulfate_experiment", &[("waters", "array"), ("cases", "array")], &[]))),
        tool("run_trace_petrology_experiment", "Compare batch melting, fractional melting and Rayleigh crystallization using trace chemistry and mineral/melt coefficients.", experiment_args(example_schema(petrology::FORMAT, "reference_trace_petrology_experiment", &[("body", "string"), ("starting_material", "object"), ("partition_data", "array"), ("cases", "array")], &[]))),
        tool("run_metamorphic_path", "Calculate the stable Al₂SiO₅ minerals along a tectonic pressure–temperature path for a mapped formation and measured mineral pool.", experiment_args(example_schema(metamorphic::FORMAT, "reference_metamorphic_path", &[("site", "object"), ("formation", "object"), ("material", "object"), ("tectonics", "object")], &[("steps_per_segment", "integer")]))),
        tool("run_whole_rock_path", "Evaluate stable phase assemblages and mass fractions along a tectonic path for the pinned Glen Roy bulk. Results distinguish reference points, interpolated amounts and mixed-assemblage boundaries.", experiment_args(example_schema(whole_rock::FORMAT, "reference_whole_rock_path", &[("site", "object"), ("formation", "object"), ("bulk_reference", "string"), ("tectonics", "object")], &[("steps_per_segment", "integer")]))),
        tool("run_metapelite_path", "Minimize Gibbs energy offline along pressure–temperature or tectonic knots. Defaults to metapelite-gibbs-minimization/v2. Specify equilibrium_model to choose v1 for archived comparisons.", experiment_args(example_schema(metapelite::FORMAT, "reference_metapelite_path", &[("bulk", "object"), ("conditions", "object")], &[("path", "object"), ("tectonics", "object"), ("formation", "object"), ("steps_per_segment", "integer"), (metapelite::METHOD_FIELD, "string")]))),
        tool("run_metabasite_path", "Evaluate a pinned amphibolite bulk along a P–T path. Returns phases, mass and volume amounts, chemistry, computational support and matching experimental observations where available.", experiment_args(example_schema(metabasite::FORMAT, "reference_metabasite_path", &[("bulk_reference", "string"), ("path", "object")], &[("steps_per_segment", "integer")]))),
        tool("inspect_calcite", "Read published unit cell vectors in angstroms and symmetry-expanded atom positions.", schema(Value::object([]))),
    ]))])
}

fn experiment_args(input: Value) -> Value {
    Value::object([
        ("type", "object".into()),
        ("properties", Value::object([("experiment", input)])),
        ("required", Value::Array(vec!["experiment".into()])),
        ("additionalProperties", Value::Bool(false)),
    ])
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
        ("description", "A mantlume-calcite-experiment/1 request. See the Scenario Experiments guide and editable examples in the TelluDeck repository.".into()),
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

fn invoke(name: &str, args: &Value) -> Result<Value, String> {
    match name {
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
        "list_atlas_packs" => Ok(Value::object([(
            "packs",
            Value::Array(atlas_packs()?.iter().map(Pack::metadata).collect()),
        )])),
        "read_subsurface_section" => {
            let pack = requested_pack(args, "Earth borehole pack")?;
            let layer = experiment::label(args, "layer")?;
            Ok(packs::subsurface::Section::read(pack, layer, args)?.report())
        }
        "read_atlas_feature" => {
            let pack = requested_pack(args, "atlas pack")?;
            let id = experiment::number(args, "feature_id")?;
            if id.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&id) {
                return Err("feature_id must be an unsigned 32-bit integer.".into());
            }
            pack.feature(experiment::label(args, "layer")?, id as u32)
        }
        "read_paper_evidence" => {
            let saved = experiment::field(args, "project")?;
            let packs = atlas_packs()?.iter().collect::<Vec<_>>();
            let radius = args
                .get("radius_km")
                .map(|_| experiment::number(args, "radius_km"))
                .transpose()?
                .unwrap_or(crate::project::paper_evidence::DEFAULT_RADIUS_KM);
            crate::project::paper_evidence::build(saved, &packs, radius)
        }
        "read_study_observations"
        | "preview_study_run"
        | "execute_study_run"
        | "replay_study_run" => {
            use crate::project::study;
            let packs = atlas_packs()?.iter().collect::<Vec<_>>();
            match name {
                "read_study_observations" => study::read(args, &packs),
                "preview_study_run" => study::approval_preview(
                    experiment::field(args, "project")?,
                    experiment::number(args, "water_g_per_100g_dry")?,
                    &packs,
                ),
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
            let pack = requested_pack(args, "Earth plate pack")?;
            let request = Value::object([
                ("format", packs::plate_model::REQUEST_FORMAT.into()),
                (
                    "points",
                    args.get("points").ok_or("Provide plate points.")?.clone(),
                ),
            ]);
            pack.reconstruction_model()?
                .reconstruct(&request, pack.content_pin())
        }
        "read_plate_topology" => {
            let pack = requested_pack(args, "Earth plate pack")?;
            let age = packs::plate_model::integer(args, "age_ma")?;
            let geometry = match args.get("include_geometry") {
                None => false,
                Some(Value::Bool(geometry)) => *geometry,
                _ => return Err("include_geometry must be a boolean.".into()),
            };
            pack.reconstruction_model()?
                .topology_report(age, geometry, pack.content_pin())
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
                    atlas_packs()?
                        .iter()
                        .filter(|p| p.body == body)
                        .map(|p| p.inspect(latitude, longitude))
                        .collect(),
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
        "run_calcite_experiment" => invoke_experiment(args, experiment::run_calcite),
        "run_sulfate_experiment" => invoke_experiment(args, sulfate::run),
        "run_trace_petrology_experiment" => invoke_experiment(args, petrology::run),
        "run_metamorphic_path" => invoke_experiment(args, metamorphic::run),
        "run_whole_rock_path" => invoke_experiment(args, whole_rock::run),
        "run_metapelite_path" => invoke_experiment(args, metapelite::run),
        "run_metabasite_path" => invoke_experiment(args, metabasite::run),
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
            let crystal = Crystal::calcite();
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
    args: &Value,
    run: fn(&Value, &[&Pack]) -> Result<Value, String>,
) -> Result<Value, String> {
    let request = args
        .get("experiment")
        .ok_or("Provide an experiment object.")?;
    let packs = if experiment::needs_packs(request) {
        atlas_packs()?.iter().collect()
    } else {
        Vec::new()
    };
    run(request, &packs)
}

pub(crate) fn atlas_packs() -> Result<&'static [Pack], String> {
    static ATLAS: OnceLock<Result<Vec<Pack>, String>> = OnceLock::new();
    ATLAS
        .get_or_init(|| {
            packs::configured_manifests()?
                .iter()
                .map(|path| Pack::open(path))
                .collect()
        })
        .as_deref()
        .map_err(Clone::clone)
}

fn requested_pack(args: &Value, kind: &str) -> Result<&'static Pack, String> {
    let (id, version) = (
        experiment::label(args, "pack_id")?,
        experiment::label(args, "version")?,
    );
    let mut candidates = atlas_packs()?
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
        Ok(value) => Value::object([
            (
                "content",
                Value::Array(vec![Value::object([
                    ("type", "text".into()),
                    ("text", value.encode().into()),
                ])]),
            ),
            ("structuredContent", value),
        ]),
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

fn respond(request: Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::text);
    if request.get("jsonrpc").and_then(Value::text) != Some("2.0") || method.is_none() {
        return Some(error(
            id.unwrap_or(Value::Null),
            -32600.0,
            "Invalid JSON-RPC request.",
        ));
    }
    let id = id?;
    let params = request.get("params");
    let response = match method.unwrap() {
        "initialize" => {
            let client_version = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::text);
            let agreed = match client_version {
                Some("2025-03-26" | "2025-06-18") => client_version.unwrap(),
                _ => PROTOCOL,
            };
            Value::object([
                ("protocolVersion", agreed.into()),
                (
                    "capabilities",
                    Value::object([(
                        "tools",
                        Value::object([("listChanged", Value::Bool(false))]),
                    )]),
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
        "tools/list" => tool_list(),
        "tools/call" => {
            let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::text) else {
                return Some(error(id, -32602.0, "A tool name is required."));
            };
            let empty = Value::object([]);
            let args = params.and_then(|p| p.get("arguments")).unwrap_or(&empty);
            if !matches!(args, Value::Object(_)) {
                return Some(error(id, -32602.0, "Tool arguments must be an object."));
            }
            content(invoke(name, args))
        }
        _ => return Some(error(id, -32601.0, "Unsupported method.")),
    };
    Some(result(id, response))
}

pub fn serve() -> io::Result<()> {
    let input = io::stdin();
    let mut output = io::stdout().lock();
    for line in input.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match parse(&line) {
            Ok(message) => respond(message),
            Err(e) => Some(error(Value::Null, -32700.0, &e)),
        };
        if let Some(message) = response {
            writeln!(output, "{}", message.encode())?;
            output.flush()?;
        }
    }
    Ok(())
}
