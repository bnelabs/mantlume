use crate::crystal::Crystal;
use crate::export::{Format, save};
use crate::{
    agent, data, experiment, export, geochronology, ingest, json, metapelite, packs, project,
    science, timescale, toluca_mixing,
};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

const HELP: &str = "\
Palikoi — offline geoscience workbench

  palikoi                              Open the workspace on macOS or show CLI usage
  palikoi simulate [--input JSON] [--frames N] [--output FILE]
  palikoi experiment INPUT.json [RESULT.json]   Run aqueous, igneous or metamorphic scenarios
  palikoi ingest sniff FILE                    Detect source encoding, headers, units and dialect
  palikoi ingest preview FILE RECIPE.json     Inspect up to 20 rows after mapping
  palikoi ingest map FILE RECIPE.json OUTPUT_PACK
  palikoi ingest verify OUTPUT_PACK          Verify pins and replay the mapping
  palikoi ingest coordinates INPUT.json      Convert DMS/DDM, UTM, OSGB36, NTv2, EPSG or custom CRS
  palikoi ingest geojson FILE OUTPUT_PACK    Create a verified atlas pack from GeoJSON
  palikoi ingest gml FILE OUTPUT_PACK        Import geographic WFS simple features
  palikoi ingest gpx FILE OUTPUT_PACK        Import field waypoints and traverses
  palikoi ingest kml FILE OUTPUT_PACK        Import geographic placemark geometry
  palikoi ingest las FILE OUTPUT_PACK        Import a well log with its original null sentinel
  palikoi ingest extract MODE [ARGS...]      Delegate MiniSEED, SAC, SEG-Y, NetCDF-4, Parquet, DuckDB, SQL, GeoTIFF, XLSX or PostGIS extraction to palikoi-ingest
  palikoi ingest fetch HTTPS_URL OUTPUT_PACK [--max-bytes N] [--pagination MODE] [--max-pages N] [--page-size N] [--auth-env VAR] [--auth-header NAME]
                                             Save a single or paginated HTTPS publisher response up to 256 MiB
  palikoi qa check INPUT [PACK...] [--out REPORT.json] [--plots DIR]
  palikoi qa export-paper INPUT [PACK...] [--out EVIDENCE.json]
  palikoi research diagnose INPUT.json      Diagnose a published capsule or field control
  palikoi research calibrate INPUT.json     Attribute water, redox buffer, bulk domain, and minor-oxide residuals
  palikoi research audit-consistency INPUT.json [RESULT.json]
                                            Audit cross-disciplinary agreements, sigma-tensions, and falsifiable next steps
  palikoi bundle verify PATH [PACK...]      Verify cold-host SHA-256 digests and replay saved bundles offline
  palikoi compositional analyze INPUT.json  Compute log-ratio transforms, simplex algebra or PCA
  palikoi section build INPUT.json          Assemble a pinned geological transect
  palikoi section gravity INPUT.json        Calculate Talwani polygon gravity
  palikoi section thermal INPUT.json        Solve steady 2D conduction with explicit boundaries
  palikoi section restore INPUT.json        Restore and balance 2D horizons with Epard–Groshong excess area
  palikoi section invert-potential INPUT.json Regularized 2D/2.5D gravity & magnetic inversion with L-curve
  palikoi section invert-thermal INPUT.json   Heterogeneous 2D thermal k/A inversion with IHFC holdout CV
  palikoi section implicit-3d INPUT.json      3D Hermite cokriging implicit model & OBJ/glTF meshes
  palikoi section slice INPUT.json            Extract oblique 2D cross-section polygons from a 3D model
  palikoi structural fabric INPUT.json      Project stereonets and compute Bingham, Vollmer, Fisher, and Kamb fabric stats
  palikoi structural paleostress INPUT.json Invert Angelier/Bott paleostress tensors and 3D slip/dilation tendencies
  palikoi spatial krige INPUT.json           Predict a field within independent terranes
  palikoi spatial krige-3d INPUT.json        3D directional variography, block kriging & seeded SGS volumes
  palikoi whole-rock ASSAY.csv PATH.json [RESULT.json]   Import an assay and solve phase equilibria
  palikoi phase-diagram PATH.json [--adaptive] [RESULT.json]
                                         Sample P–T sections and sweep water and ferric Fe
  palikoi geochron summary PACK LAYER [FILTER.json]
  palikoi geochron weighted INPUT.json [RESULT.json]
  palikoi geochron compare INPUT.json [RESULT.json]
  palikoi geochron concordia INPUT.json [RESULT.json]
  palikoi geochron luhf INPUT.json|INPUT.csv [RESULT.json]
  palikoi geochron luhf-pack PACK LAYER [RESULT.json]
  palikoi geochron replay RESULT.json
  palikoi isotopes stable INPUT.json [RESULT.json]      VSMOW/VPDB, fractionation, Rayleigh, water-rock, Delta47
  palikoi isotopes radiogenic INPUT.json [RESULT.json]  Initial Sr-Nd-Pb, CHUR/DM, Stacey-Kramers, mixing & AFC
  palikoi isotopes isochron INPUT.json [RESULT.json]    York (2004) correlated-error isochron regression & age
  palikoi isotopes cosmogenic INPUT.json [RESULT.json]  Stone (2000) 10Be/26Al exposure, erosion & burial banana
  palikoi uq sobol SETUP.json [RESULT.json]
  palikoi uq invert SETUP.json [RESULT.json]
  palikoi uq derivatives SETUP.json [RESULT.json]
  palikoi uq nested SETUP.json [RESULT.json]
  palikoi uq joint SETUP.json [RESULT.json]
  palikoi diffusion closure SETUP.json [RESULT.json]
  palikoi diffusion trajectory SETUP.json [RESULT.json]
  palikoi thermobarometry INPUT.json [RESULT.json]
  palikoi magma afc INPUT.json [RESULT.json]
  palikoi magma viscosity INPUT.json [RESULT.json]
  palikoi magma degas INPUT.json [RESULT.json]
  palikoi magma emulate QUERY.json [RESULT.json]
  palikoi aqueous speciate INPUT.json [RESULT.json]
  palikoi aqueous eh-ph INPUT.json [RESULT.json]
  palikoi aqueous transport INPUT.json [RESULT.json]
  palikoi aqueous flow-2d INPUT.json [RESULT.json]       2D confined/unconfined groundwater flow & streamlines
  palikoi aqueous kinetic-transport INPUT.json [RESULT.json]  TST mineral kinetics & Na-Ca-Mg cation exchange
  palikoi paleomag demag INPUT.json [RESULT.json]         Zijderveld projection & Kirschvink (1980) PCA
  palikoi paleomag directions INPUT.json [RESULT.json]    Fisher stats, Tauxe fold/reversal test & APWP overlay
  palikoi stratigraphy backstrip INPUT.json [RESULT.json]
  palikoi stratigraphy maturity INPUT.json [RESULT.json]
  palikoi stratigraphy age-depth INPUT.json [RESULT.json]
  palikoi stratigraphy paleobio INPUT.json [RESULT.json]
  palikoi tectonics seismicity INPUT.json [RESULT.json]
  palikoi tectonics seismicity CATALOG.csv [RESULT.json] --magnitude-type TYPE [--bin-width WIDTH]
  palikoi tectonics strength INPUT.json [RESULT.json]
  palikoi tectonics fault-stress INPUT.json [RESULT.json]
  palikoi tectonics strain INPUT.json [RESULT.json]       Delaunay & Shen GNSS velocity-gradient strain tensor
  palikoi tectonics invert-slip INPUT.json [RESULT.json]  Bounded Okada rectangular fault-slip inversion
  palikoi seismology catalog INPUT.json [RESULT.json]     Gutenberg-Richter Mc/b-value MLE & bootstrap CI
  palikoi seismology moment-tensor INPUT.json [RESULT.json] ISO/DC/CLVD moment tensor & nodal beachball
  palikoi seismology crustal INPUT.json [RESULT.json]     1D layered P/S arrivals, Wadati Vp/Vs & H-kappa stack
  palikoi geomorph drainage INPUT.json [RESULT.json]
  palikoi geomorph flexure INPUT.json [RESULT.json]
  palikoi spectra unmix INPUT.json [RESULT.json]
  palikoi crystal xrd INPUT.json [RESULT.json]
  palikoi planetary csfd INPUT.json [RESULT.json]
  palikoi project assays               List local assay selections and their sources
  palikoi project save SETUP.json PROJECT.json    Bind a survey polygon, assay and simulation
  palikoi project open PROJECT.json [REPLAY.json]   Verify the saved records and recalculate offline
  palikoi project migrate PROJECT.json PINNED.json  Verify and write a content-pinned project
  palikoi project upgrade-model PROJECT.json PORTABLE.json
                                                    Verify and calculate a new portable metapelite project
  palikoi project export-transect PROJECT.json [--table trajectory|phases|components] [OUTPUT.csv]
                                         Verify and export a coupled transect table
  palikoi project export-paper PROJECT.json [EVIDENCE.json] [--radius-km KM]
  palikoi project export-viewer INPUT.json OUTPUT.html
                                         Verify manuscript evidence and collect local study data
  palikoi study read LOCATION.json [EVIDENCE.json]
  palikoi assistant preview ACTION.json [--project PROJECT.json] [--target FILE] [--destination NEW_PACK]
  palikoi assistant execute PREVIEW.json --approve SHA256 [--project PROJECT.json] [--target FILE]
  palikoi study preview PROJECT.json [--parameter KEY] VALUE [PREVIEW.json]
                                         Defaults to h2o_g_per_100g_dry. Also accepts fe3_fraction,
                                         fluid_rate_per_myr, melt_rate_per_myr and base_temperature_c.
  palikoi study preview-suite PROJECT.json SUITE.json [PREVIEW.json]
  palikoi study analyze OBSERVATIONS.json ASSUMPTIONS.json [RECEIPT.json]
  palikoi study cooling-ages PROJECT.json OBSERVATIONS.json [RECEIPT.json]
  palikoi study execute PROJECT.json PREVIEW.json APPROVED_SHA256 [RECEIPT.json]
  palikoi study replay RECEIPT.json
  palikoi study export-paper RECEIPT.json [EVIDENCE.json]
  palikoi study claim-audit INPUT.json [RESULT.json]
  palikoi samples FILE.csv             Validate and list georeferenced sample records
  palikoi sources                      Show the bundled scientific source manifest
  palikoi timescale [AGE_MA]            Show the Earth chart or the intervals containing an age
  palikoi atlas catalog                 List curated offline data sources
  palikoi atlas verify PACK [--preset ID]   Validate an extracted pack and show its layers
  palikoi atlas inspect PACK LAT LON    Read source features and grid values at a coordinate
  palikoi atlas feature PACK LAYER ID   Read the publisher attributes of one feature
  palikoi atlas profile PACK LAYER START_LAT START_LON END_LAT END_LON SAMPLES [PROFILE.csv]
  palikoi atlas install-iodp313 NEW_PACK_FOLDER
  palikoi atlas subsurface PACK LAYER START_LAT START_LON END_LAT END_LON MAX_OFFSET_M [SECTION.csv]
  palikoi atlas reconstruct PACK POINTS.json           Reconstruct points through a pinned plate model
  palikoi atlas plate-topology PACK AGE_MA [--geometry]  Read a whole-Ma resolved Earth topology
  palikoi atlas plate-kinematics PACK POINTS.json
  palikoi atlas import-ages INPUT.csv NEW_PACK_FOLDER PACK_ID [csv-dot|semicolon-comma|tsv-dot|…]
  palikoi atlas sources                 List public geology and mission data catalogs
  palikoi atlas source-query PRODUCT [REGION [COUNT [OFFSET]]]
                                         Show a bounded publisher API request
  palikoi atlas source-report PRODUCT RESPONSE.json
                                         Verify a saved publisher response and report its digest
  palikoi atlas import-source PRODUCT RESPONSE.json PACK ID [ROW] [--request REGION COUNT OFFSET]
                                         Add selected publisher features to a new offline pack
  palikoi atlas import-georoc SOURCE.csv PACK ID [FIRST_ROW COUNT]
                                         Import an original GEOROC Anatolia–Iran Belt table page
  palikoi atlas literature [QUERY]      View the ranked literature screen or match a paper
  palikoi atlas researchers [QUERY]     Search ranked researcher profiles, including rank:N
  palikoi atlas literature-datasets [QUERY]  Browse cited datasets by DOI, title, creator, publisher or terms
  palikoi atlas keskin [SAMPLE_ID]      Read cited Erzurum–Kars observations and geological age context
  palikoi atlas toluca [SAMPLE_ID]      Read cited Nevado de Toluca whole-rock assays
  palikoi atlas list                    List packs configured in the local atlas
  palikoi mcp                          Start the local MCP stdio service
  palikoi --version

Output formats: CSV, XLSX, PDF, JSON, AVI and OBJ.
Optional local reference data: PALIKOI_REFERENCE_DATA.
";

struct Options {
    positionals: Vec<OsString>,
    flags: BTreeMap<&'static str, Vec<OsString>>,
}

impl Options {
    fn parse(
        arguments: Vec<OsString>,
        prefix: usize,
        flags: &[(&'static str, usize)],
    ) -> Result<Self, String> {
        let mut arguments = arguments.into_iter();
        let mut parsed = Self {
            positionals: arguments.by_ref().take(prefix).collect(),
            flags: BTreeMap::new(),
        };
        while let Some(argument) = arguments.next() {
            if argument == "--" {
                parsed.positionals.extend(arguments);
                break;
            }
            let Some(flag) = argument.to_str().filter(|name| name.starts_with("--")) else {
                parsed.positionals.push(argument);
                continue;
            };
            let &(name, arity) = flags
                .iter()
                .find(|(name, _)| *name == flag)
                .ok_or_else(|| format!("Unknown option {flag}. See --help for this command."))?;
            if parsed.flags.contains_key(name) {
                return Err(format!("Specify {name} only once."));
            }
            let values: Vec<_> = arguments.by_ref().take(arity).collect();
            if values.len() != arity
                || values.iter().any(|value| {
                    value == "-h" || value.to_str().is_some_and(|text| text.starts_with("--"))
                })
            {
                return Err(format!("Expected {arity} value(s) after {name}."));
            }
            parsed.flags.insert(name, values);
        }
        Ok(parsed)
    }

    fn value(&self, flag: &str) -> Option<&OsStr> {
        self.values(flag).first().map(OsString::as_os_str)
    }

    fn values(&self, flag: &str) -> &[OsString] {
        self.flags.get(flag).map_or(&[], Vec::as_slice)
    }
}

fn subcommand_help(command: &str, subcommand: Option<&str>) -> Result<(), String> {
    let topic = subcommand.map_or_else(|| command.to_owned(), |sub| format!("{command} {sub}"));
    let mut found = false;
    let mut printing = false;
    for line in HELP.lines() {
        if let Some(syntax) = line.strip_prefix("  palikoi ") {
            printing = syntax
                .strip_prefix(&topic)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(' '));
        } else {
            printing &= line.starts_with("    ");
        }
        if printing {
            found = true;
            println!("{line}");
        }
    }
    if !found {
        return Err(format!("Unknown command {topic}. Run palikoi --help."));
    }
    Ok(())
}

pub(super) fn execute(arguments: Vec<OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let command = arguments.first().and_then(|arg| arg.to_str());
    if matches!(command, Some("--help" | "-h")) {
        print!("{HELP}");
        return Ok(());
    }
    if command == Some("--version") || command == Some("-V") {
        if arguments.len() != 1 {
            return Err("Use palikoi --version.".into());
        }
        println!("Palikoi {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let group = matches!(
        command,
        Some("atlas" | "project" | "study" | "geochron" | "ingest" | "qa" | "assistant")
    ) || crate::research::WORKFLOWS
        .iter()
        .any(|workflow| command == Some(workflow.command) && !workflow.action.is_empty());
    let subcommand = if group {
        arguments
            .get(1)
            .and_then(|arg| arg.to_str())
            .filter(|arg| !arg.starts_with('-'))
    } else {
        None
    };
    if arguments
        .iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--help" || arg == "-h")
        && let Some(command) = command
    {
        subcommand_help(command, subcommand)?;
        return Ok(());
    }
    let known_flags: &[(&str, usize)] = match (command, subcommand) {
        (Some("simulate"), _) => &[("--frames", 1), ("--input", 1), ("--output", 1)],
        (Some("phase-diagram"), _) => &[("--adaptive", 0)],
        (Some("atlas"), Some("verify")) => &[("--preset", 1)],
        (Some("atlas"), Some("plate-topology")) => &[("--geometry", 0)],
        (Some("atlas"), Some("import-source")) => &[("--request", 3)],
        (Some("project"), Some("export-transect")) => &[("--table", 1)],
        (Some("project"), Some("export-paper")) => &[("--radius-km", 1)],
        (Some("study"), Some("preview")) => &[("--parameter", 1)],
        (Some("assistant"), Some("preview")) => {
            &[("--project", 1), ("--target", 1), ("--destination", 1)]
        }
        (Some("assistant"), Some("execute")) => {
            &[("--project", 1), ("--target", 1), ("--approve", 1)]
        }
        (Some("qa"), Some("check")) => &[("--out", 1), ("--plots", 1)],
        (Some("qa"), Some("export-paper")) => &[("--out", 1)],
        (Some("tectonics"), Some("seismicity")) => &[("--magnitude-type", 1), ("--bin-width", 1)],
        _ => &[],
    };
    let prefix = if subcommand.is_some() { 2 } else { 1 };
    let options = Options::parse(arguments, prefix, known_flags)?;
    let arguments = &options.positionals;
    let command = arguments.first().and_then(|arg| arg.to_str());
    if let Some(workflow) = crate::research::WORKFLOWS.iter().find(|workflow| {
        command == Some(workflow.command)
            && (workflow.action.is_empty()
                || arguments.get(1).and_then(|arg| arg.to_str()) == Some(workflow.action))
    }) {
        let index = if workflow.action.is_empty() { 1 } else { 2 };
        if !(index + 1..=index + 2).contains(&arguments.len()) {
            return Err(format!(
                "Use palikoi {} {} INPUT.json [RESULT.json].",
                workflow.command, workflow.action
            )
            .into());
        }
        let path = Path::new(&arguments[index]);
        if workflow.command == "tectonics" && workflow.action == "seismicity" {
            if let Some("csv") = path.extension().and_then(|s| s.to_str()) {
                let kind = options
                    .value("--magnitude-type")
                    .and_then(|s| s.to_str())
                    .ok_or("Specify --magnitude-type for the CSV catalog.")?;
                let width = options
                    .value("--bin-width")
                    .map(|value| value.to_string_lossy().parse::<f64>())
                    .transpose()?
                    .unwrap_or(0.1);
                let csv = experiment::read_json_text(path, 20_000_000, "earthquake catalog")?;
                let source = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or("Name the CSV catalog.")?;
                let result = crate::tectonics::seismicity_csv(&csv, source, kind, width)?;
                return print_experiment(&result, arguments.get(index + 1).map(Path::new));
            }
            if options.value("--magnitude-type").is_some() || options.value("--bin-width").is_some()
            {
                return Err(
                    "Supply the magnitude type and bin width inside a JSON catalog request.".into(),
                );
            }
        }
        let input = experiment::read_json(path, 20_000_000, "scientific workflow")?;
        let installed = if workflow.needs_packs(&input) {
            open_registered_packs()?
        } else {
            Vec::new()
        };
        let result = workflow.run(&input, &installed.iter().collect::<Vec<_>>())?;
        return print_experiment(&result, arguments.get(index + 1).map(Path::new));
    }
    match command {
        None if arguments.is_empty() => {
            #[cfg(target_os = "macos")]
            crate::native::launch()?;
            #[cfg(not(target_os = "macos"))]
            print!("{HELP}");
        }
        Some("sources") if arguments.len() == 1 => println!("{}", agent::sources().encode()),
        Some("geochron") => run_geochron(arguments)?,
        Some("ingest") => run_ingest(arguments)?,
        Some("bundle") if arguments.len() >= 3 && arguments[1].to_str() == Some("verify") => {
            let locations = arguments[3..]
                .iter()
                .map(std::path::PathBuf::from)
                .collect::<Vec<_>>();
            let packs = if locations.is_empty() {
                open_registered_packs().unwrap_or_default()
            } else {
                packs::open_manifests(&locations)?
            };
            let refs = packs.iter().collect::<Vec<_>>();
            let report = project::bundle_verify::verify(Path::new(&arguments[2]), &refs)?;
            println!("{}", report.encode());
            if report.get("status").and_then(json::Value::text) != Some("verified") {
                return Err("Bundle verification failed.".into());
            }
        }
        Some("qa")
            if arguments.len() >= 3
                && matches!(arguments[1].to_str(), Some("check" | "export-paper")) =>
        {
            let locations = arguments[3..]
                .iter()
                .map(std::path::PathBuf::from)
                .collect::<Vec<_>>();
            let packs = if locations.is_empty() {
                open_registered_packs()?
            } else {
                packs::open_manifests(&locations)?
            };
            let refs = packs.iter().collect::<Vec<_>>();
            let input = Path::new(&arguments[2]);
            let mut audit = if arguments[1] == "export-paper" {
                project::paper_evidence::quality(input, &refs)?
            } else {
                crate::qa::audit(input, &refs)?
            };
            if let Some(output) = options.value("--plots") {
                let directory = Path::new(output);
                let plots = crate::qa::plot_files(&audit)?;
                std::fs::create_dir(directory)?;
                let mut sha256 = Vec::new();
                for (name, svg) in plots {
                    export::atomic_create(&directory.join(name), |file| {
                        file.write_all(svg.as_bytes())
                    })?;
                    sha256.push((name, packs::sha256_hex(svg.as_bytes()).into()));
                }
                if let json::Value::Object(fields) = &mut audit {
                    fields.insert("plots_sha256".into(), json::Value::object(sha256));
                }
            }
            if let Some(output) = options.value("--out") {
                export::atomic_create(Path::new(output), |file| {
                    writeln!(file, "{}", audit.encode())
                })?;
            }
            println!("{}", audit.encode());
        }
        Some("stratigraphy")
            if arguments.get(1).and_then(|arg| arg.to_str()) == Some("paleobio")
                && (3..=4).contains(&arguments.len()) =>
        {
            let request = experiment::read_json(
                Path::new(&arguments[2]),
                20_000_000,
                "paleobiogeography request",
            )?;
            let installed = open_registered_packs()?;
            let refs = installed.iter().collect::<Vec<_>>();
            let output = crate::stratigraphy::paleobio::run(&request, &refs)?;
            print_experiment(&output, arguments.get(3).map(Path::new))?;
        }
        Some("timescale") if arguments.len() <= 2 => {
            let age = arguments
                .get(1)
                .map(|argument| {
                    argument
                        .to_str()
                        .ok_or("Expected an Earth age in Ma.")?
                        .parse::<f64>()
                        .map_err(|_| "Expected an Earth age in Ma.")
                })
                .transpose()?;
            print_experiment(&timescale::chart().report(age)?, None)?;
        }
        Some("mcp") if arguments.len() == 1 => agent::serve()?,
        Some("atlas") => {
            let subcommand = arguments.get(1).and_then(|argument| argument.to_str());
            let number = |index: usize| -> Result<f64, Box<dyn std::error::Error>> {
                Ok(arguments[index]
                    .to_str()
                    .ok_or("Expected a numeric coordinate.")?
                    .parse()?)
            };
            let result = match (subcommand, arguments.len()) {
                (Some("verify"), 3) => {
                    if let Some(preset) = options.value("--preset") {
                        let id = preset.to_str().ok_or("Expected a catalog pack ID.")?;
                        packs::catalog::preset(id)?
                            .open(Path::new(&arguments[2]))?
                            .verify()?
                    } else {
                        packs::Pack::open(Path::new(&arguments[2]))?.verify()?
                    }
                }
                (Some("reconstruct"), 4) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let request = experiment::read_json(
                        Path::new(&arguments[3]),
                        2_000_000,
                        "plate point request",
                    )?;
                    pack.reconstruction_model()?
                        .reconstruct(&request, pack.content_pin()?)?
                }
                (Some("plate-topology"), 4) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let age = arguments[3]
                        .to_str()
                        .ok_or("Expected a whole-Ma age.")?
                        .parse()?;
                    pack.reconstruction_model()?.topology_report(
                        age,
                        options.flags.contains_key("--geometry"),
                        pack.content_pin()?,
                    )?
                }
                (Some("plate-kinematics"), 4) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let request = experiment::read_json(
                        Path::new(&arguments[3]),
                        2_000_000,
                        "plate kinematics request",
                    )?;
                    pack.reconstruction_model()?
                        .kinematics(&request, pack.content_pin()?)?
                }
                (Some("catalog"), 2) => packs::catalog::metadata(),
                (Some("sources"), 2) => packs::catalog::database_metadata(),
                (Some("literature"), 2 | 3) => {
                    packs::literature::report(arguments.get(2).and_then(|v| v.to_str()))
                }
                (Some("researchers"), 2 | 3) => {
                    packs::literature::researchers(arguments.get(2).and_then(|v| v.to_str()))
                }
                (Some("literature-datasets"), 2 | 3) => {
                    packs::literature::datasets(arguments.get(2).and_then(|v| v.to_str()))
                }
                (Some("toluca"), 2 | 3) => {
                    toluca_mixing::report(arguments.get(2).and_then(|v| v.to_str()))?
                }
                (Some("keskin"), 2 | 3) => {
                    packs::literature::keskin_report(arguments.get(2).and_then(|v| v.to_str()))?
                }
                (Some("source-query"), 3..=6) => {
                    let product = packs::public_data::product(
                        arguments[2]
                            .to_str()
                            .ok_or("Expected a public product ID.")?,
                    )?;
                    let region = arguments
                        .get(3)
                        .map_or(Some("all"), |value| value.to_str())
                        .ok_or("Expected a region from the source catalog.")?;
                    let count = match arguments.get(4) {
                        Some(value) => value.to_str().ok_or("Expected a record count.")?.parse()?,
                        None => product.default_count(),
                    };
                    let offset = arguments
                        .get(5)
                        .map_or(Some("0"), |value| value.to_str())
                        .ok_or("Expected a zero-based offset.")?
                        .parse()?;
                    let url = product.query(region, count, offset)?;
                    json::Value::object([
                        (
                            "product",
                            arguments[2].to_string_lossy().into_owned().into(),
                        ),
                        ("url", url.into()),
                    ])
                }
                (Some("source-report"), 4) => {
                    let product = packs::public_data::product(
                        arguments[2]
                            .to_str()
                            .ok_or("Expected a public product ID.")?,
                    )?;
                    packs::public_data::Response::read(product, Path::new(&arguments[3]))?
                        .metadata()
                }
                (Some("import-source"), 6 | 7) => {
                    let product = packs::public_data::product(
                        arguments[2]
                            .to_str()
                            .ok_or("Expected a public product ID.")?,
                    )?;
                    let id = arguments[5].to_str().ok_or("Expected a pack ID.")?;
                    let record = arguments
                        .get(6)
                        .map(|value| {
                            value
                                .to_str()
                                .and_then(|row| row.parse::<usize>().ok())
                                .and_then(|row| row.checked_sub(1))
                                .ok_or("Specify a one-based publisher response row.")
                        })
                        .transpose()?;
                    let response =
                        packs::public_data::Response::read(product, Path::new(&arguments[3]))?;
                    let query = if let [region, count, offset] = options.values("--request") {
                        let region = region.to_str().ok_or("Expected a request region.")?;
                        let count = count.to_str().ok_or("Expected a request count.")?.parse()?;
                        let offset = offset
                            .to_str()
                            .ok_or("Expected a request offset.")?
                            .parse()?;
                        let url = product.query(region, count, offset)?;
                        response.matches_query(region, count)?;
                        Some(url)
                    } else {
                        None
                    };
                    response
                        .to_pack(Path::new(&arguments[4]), id, record, query.as_deref())?
                        .verify()?
                }
                (Some("import-ages"), 5 | 6) => {
                    let id = arguments[4].to_str().ok_or("Expected a pack ID.")?;
                    let format = arguments
                        .get(5)
                        .map_or(Some("csv-dot"), |value| value.to_str())
                        .ok_or("Expected a table format.")?;
                    packs::age_table::import(
                        Path::new(&arguments[2]),
                        Path::new(&arguments[3]),
                        id,
                        format,
                    )?
                    .metadata()?
                }
                (Some("import-georoc"), 5 | 7) => {
                    let id = arguments[4].to_str().ok_or("Expected a pack ID.")?;
                    let page = if arguments.len() == 7 {
                        (
                            arguments[5]
                                .to_str()
                                .ok_or("Expected a first data row.")?
                                .parse()?,
                            arguments[6]
                                .to_str()
                                .ok_or("Expected a row count.")?
                                .parse()?,
                        )
                    } else {
                        (1, 25)
                    };
                    packs::georoc::import(
                        Path::new(&arguments[2]),
                        Path::new(&arguments[3]),
                        id,
                        page,
                        None,
                    )?
                    .verify()?
                }
                (Some("inspect"), 5) => {
                    let (latitude, longitude) = (number(3)?, number(4)?);
                    if !packs::valid_coordinate(latitude, longitude) {
                        return Err("Use latitude ±90° and east longitude ±180°.".into());
                    }
                    packs::Pack::open(Path::new(&arguments[2]))?.inspect(latitude, longitude)?
                }
                (Some("list"), 2) => json::Value::Array(
                    open_registered_packs()?
                        .iter()
                        .map(packs::Pack::summary)
                        .collect(),
                ),
                (Some("feature"), 5) => {
                    let id = arguments[4]
                        .to_str()
                        .ok_or("Expected the numeric feature ID.")?
                        .parse()?;
                    let layer = arguments[3].to_str().ok_or("Expected the layer ID.")?;
                    packs::Pack::open(Path::new(&arguments[2]))?.feature(layer, id)?
                }
                (Some("profile"), 9 | 10) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let id = arguments[3]
                        .to_str()
                        .ok_or("Expected the elevation layer ID.")?;
                    let layer = pack.layer(id)?;
                    let coordinate =
                        |start| -> Result<experiment::Coordinate, Box<dyn std::error::Error>> {
                            Ok(experiment::Coordinate {
                                lat: number(start)?,
                                lon: number(start + 1)?,
                            })
                        };
                    let count = arguments[8]
                        .to_str()
                        .ok_or("Expected a whole-number sample count.")?
                        .parse()?;
                    let report = packs::profile::Profile::sample(
                        &pack,
                        layer,
                        coordinate(4)?,
                        coordinate(6)?,
                        count,
                    )?;
                    return print_csv(&report.csv(), arguments.get(9).map(Path::new));
                }
                (Some("install-iodp313"), 3) => {
                    packs::subsurface::install(Path::new(&arguments[2]))?.metadata()?
                }
                (Some("subsurface"), 9 | 10) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let layer = arguments[3]
                        .to_str()
                        .ok_or("Expected the borehole layer ID.")?;
                    let request = json::Value::object([
                        ("start_latitude", number(4)?.into()),
                        ("start_longitude", number(5)?.into()),
                        ("end_latitude", number(6)?.into()),
                        ("end_longitude", number(7)?.into()),
                        ("max_offset_m", number(8)?.into()),
                    ]);
                    let section = packs::subsurface::Section::read(&pack, layer, &request)?;
                    if let Some(output) = arguments.get(9) {
                        return print_csv(&section.csv(), Some(Path::new(output)));
                    }
                    section.report()
                }
                _ => {
                    return Err(
                        "Unknown atlas command or missing arguments. See palikoi --help.".into(),
                    );
                }
            };
            println!("{}", result.encode());
        }
        Some("samples") if arguments.len() == 2 => {
            let samples = data::import_sites(Path::new(&arguments[1]))?;
            let values = samples
                .into_iter()
                .map(|site| {
                    json::Value::object([
                        ("name", site.name.into()),
                        ("latitude", site.latitude.into()),
                        ("longitude", site.longitude.into()),
                        ("source", site.source.into()),
                        (
                            "input",
                            site.scenario
                                .map_or(json::Value::Null, export::scenario_fields),
                        ),
                    ])
                })
                .collect();
            println!("{}", json::Value::Array(values).encode());
        }
        Some("experiment") if (2..=3).contains(&arguments.len()) => {
            let request = experiment::read_request(Path::new(&arguments[1]))?;
            run_experiment(&request, arguments.get(2).map(Path::new))?;
        }
        Some("whole-rock") if (3..=4).contains(&arguments.len()) => {
            let mut request = experiment::read_request(Path::new(&arguments[2]))?;
            metapelite::import_assay(&mut request, Path::new(&arguments[1]))?;
            run_experiment(&request, arguments.get(3).map(Path::new))?;
        }
        Some("phase-diagram") if (2..=3).contains(&arguments.len()) => {
            let request = experiment::read_request(Path::new(&arguments[1]))?;
            let packs = experiment_packs(&request)?;
            let installed = packs.iter().collect::<Vec<_>>();
            let sampling = options.flags.contains_key("--adaptive").into();
            let report = metapelite::diagram::run(&request, &installed, sampling)?;
            print_experiment(&report, arguments.get(2).map(Path::new))?;
        }
        Some("project")
            if arguments.len() == 4
                && arguments.get(1).is_some_and(|arg| arg == "export-viewer") =>
        {
            export::viewer::save(
                Path::new(&arguments[2]),
                Path::new(&arguments[3]),
                open_registered_packs,
            )?;
        }
        Some("project") => {
            let registered = open_registered_packs()?;
            let installed: Vec<_> = registered.iter().collect();
            match (
                arguments.get(1).and_then(|arg| arg.to_str()),
                arguments.len(),
            ) {
                (Some("assays"), 2) => print_experiment(&project::assays(&installed)?, None)?,
                (Some("save"), 4) => {
                    let setup = experiment::read_request(Path::new(&arguments[2]))?;
                    let document = project::create(&setup, &installed)?;
                    print_experiment(&document, Some(Path::new(&arguments[3])))?;
                }
                (Some("open"), 3 | 4) => {
                    let document = project::read(Path::new(&arguments[2]))?;
                    let replay = project::reopen(&document, &installed)?;
                    print_experiment(&replay, arguments.get(3).map(Path::new))?;
                }
                (Some("migrate"), 4) => {
                    let input = Path::new(&arguments[2]);
                    let output = Path::new(&arguments[3]);
                    distinct_project_output(input, output)?;
                    let document = project::read(input)?;
                    let migrated = project::migrate(&document, &installed)?;
                    print_experiment(&migrated, Some(output))?;
                }
                (Some("upgrade-model"), 4) => {
                    let report = project::upgrade_model(
                        Path::new(&arguments[2]),
                        Path::new(&arguments[3]),
                        &installed,
                    )?;
                    print_experiment(&report, None)?;
                }
                (Some("export-transect"), 3 | 4) => {
                    use project::transect_csv::Table;

                    let input = Path::new(&arguments[2]);
                    let table = match options.value("--table") {
                        Some(table) => {
                            Table::parse(table.to_str().ok_or("Expected a CSV table name.")?)?
                        }
                        None => Table::Trajectory,
                    };
                    let output = arguments.get(3).map(Path::new);
                    if let Some(path) = output {
                        distinct_project_output(input, path)?;
                    }
                    let document = project::read(input)?;
                    let csv = project::transect_csv::export(&document, &installed, table)?;
                    print_csv(&csv, output)?;
                }
                (Some("export-paper"), 3 | 4) => {
                    let input = Path::new(&arguments[2]);
                    let radius = options
                        .value("--radius-km")
                        .map(|value| {
                            value
                                .to_str()
                                .ok_or("Enter the study radius in kilometres.")?
                                .parse::<f64>()
                                .map_err(|_| "Enter the study radius in kilometres.")
                        })
                        .transpose()?
                        .unwrap_or(project::paper_evidence::DEFAULT_RADIUS_KM);
                    let evidence =
                        project::paper_evidence::build(&project::read(input)?, &installed, radius)?;
                    if let Some(output) = arguments.get(3) {
                        let output = Path::new(output);
                        distinct_project_output(input, output)?;
                        project::paper_evidence::save(output, &evidence)?;
                    } else {
                        println!("{}", evidence.encode());
                    }
                }
                _ => {
                    return Err(
                        "Use project assays, save, open, migrate, upgrade-model, export-transect or export-paper. See --help."
                            .into(),
                    );
                }
            }
        }
        Some("assistant") => {
            let [_, verb, input] = arguments.as_slice() else {
                return Err(
                    "See palikoi assistant --help for action preview and execution.".into(),
                );
            };
            let project = options
                .value("--project")
                .map(|file| project::read(Path::new(file)))
                .transpose()?;
            let target = options.value("--target").map(Path::new);
            let current = project::read(Path::new(input))?;
            let registered = open_registered_packs()?;
            let packs = registered.iter().collect::<Vec<_>>();
            let value = match verb.to_str() {
                Some("preview") => {
                    let destination = options.value("--destination").map(Path::new);
                    let review = crate::assistant::preview(
                        &current,
                        project.as_ref(),
                        target,
                        destination,
                        &packs,
                    )?;
                    json::Value::object([
                        ("approval_sha256", project::study::digest(&review).into()),
                        ("review", review),
                    ])
                }
                Some("execute") => crate::assistant::execute(
                    &current,
                    options
                        .value("--approve")
                        .and_then(|v| v.to_str())
                        .ok_or("Approve the preview SHA-256.")?,
                    project.as_ref(),
                    target,
                    &packs,
                )?,
                _ => return Err("Choose assistant preview or execute.".into()),
            };
            println!("{}", value.encode());
        }
        Some("study") => {
            use project::study;
            let packs_for_saved = |saved: &json::Value| -> Result<Vec<packs::Pack>, String> {
                if crate::research::saved_needs_packs(saved) == Some(false) {
                    Ok(Vec::new())
                } else {
                    open_registered_packs()
                }
            };
            let (value, output) = match (
                arguments.get(1).and_then(|arg| arg.to_str()),
                arguments.len(),
            ) {
                (Some("read"), 3 | 4) => {
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::read(
                            &experiment::read_request(Path::new(&arguments[2]))?,
                            &installed,
                        )?,
                        arguments.get(3),
                    )
                }
                (Some("preview"), 4 | 5) => {
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::approval_preview_for(
                            &project::read(Path::new(&arguments[2]))?,
                            options
                                .value("--parameter")
                                .map_or(Ok("h2o_g_per_100g_dry"), |value| {
                                    value.to_str().ok_or("Enter a Study parameter key.")
                                })?,
                            arguments[3]
                                .to_str()
                                .ok_or("Enter the proposed parameter value.")?
                                .parse()?,
                            &installed,
                        )?,
                        arguments.get(4),
                    )
                }
                (Some("preview-suite"), 4 | 5) => {
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::preview_suite(
                            &project::read(Path::new(&arguments[2]))?,
                            &project::read(Path::new(&arguments[3]))?,
                            &installed,
                        )?,
                        arguments.get(4),
                    )
                }
                (Some("analyze"), 4 | 5) => {
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::analyze(
                            &project::read(Path::new(&arguments[2]))?,
                            &project::read(Path::new(&arguments[3]))?,
                            &installed,
                        )?,
                        arguments.get(4),
                    )
                }
                (Some("cooling-ages"), 4 | 5) => {
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::orogenic(
                            &project::read(Path::new(&arguments[2]))?,
                            &project::read(Path::new(&arguments[3]))?,
                            &installed,
                        )?,
                        arguments.get(4),
                    )
                }
                (Some("execute"), 5 | 6) => {
                    let project = project::read(Path::new(&arguments[2]))?;
                    let preview = project::read(Path::new(&arguments[3]))?;
                    let approved = arguments[4]
                        .to_str()
                        .ok_or("Enter the approved preview SHA-256.")?;
                    if experiment::label(&preview, "plan_sha256")? != approved {
                        return Err("The preview file has a different SHA-256.".into());
                    }
                    let registered = open_registered_packs()?;
                    let installed: Vec<_> = registered.iter().collect();
                    (
                        study::execute(
                            &project,
                            experiment::field(&preview, "plan")?,
                            approved,
                            &installed,
                        )?,
                        arguments.get(5),
                    )
                }
                (Some("replay"), 3) => {
                    let saved = project::read(Path::new(&arguments[2]))?;
                    let registered = packs_for_saved(&saved)?;
                    let installed: Vec<_> = registered.iter().collect();
                    (study::replay(&saved, &installed)?, None)
                }
                (Some("export-paper"), 3 | 4) => {
                    let saved = project::read(Path::new(&arguments[2]))?;
                    let registered = packs_for_saved(&saved)?;
                    let installed: Vec<_> = registered.iter().collect();
                    let evidence = if experiment::label(&saved, "format")? == study::COMPARISON {
                        project::paper_evidence::comparison(&saved, &installed)?
                    } else {
                        project::paper_evidence::analysis(&saved, &installed)?
                    };
                    (evidence, arguments.get(3))
                }
                _ => {
                    return Err("See palikoi study --help for the available commands.".into());
                }
            };
            if let Some(output) = output {
                study::save(Path::new(output), &value)?;
            } else {
                println!("{}", value.encode());
            }
        }
        Some("simulate") if arguments.len() == 1 => {
            let frames = options.value("--frames").map_or(Ok(81), |value| {
                value
                    .to_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or("Expected a whole-number frame count.")
            })?;
            let scenario = if let Some(path) = options.value("--input") {
                let mut content = String::new();
                File::open(path)?
                    .take(1_000_001)
                    .read_to_string(&mut content)?;
                if content.len() > 1_000_000 {
                    return Err("Input JSON exceeds 1 MB.".into());
                }
                let value = json::parse(content.trim_start_matches('\u{feff}'))?;
                export::parse_scenario(value.get("inputs").unwrap_or(&value))?
            } else {
                science::Scenario::default()
            };
            let run = science::simulate(scenario, frames)?;
            if let Some(path) = options.value("--output").map(Path::new) {
                let format = Format::for_path(path)?;
                save(path, format, &run, &Crystal::calcite()?)?;
                println!("{}", path.display());
            } else {
                println!("{}", export::run_json(&run).encode());
            }
        }
        _ => return Err("Unknown command. Run palikoi --help.".into()),
    }
    Ok(())
}

fn distinct_project_output(input: &Path, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if output.exists() && output.canonicalize()? == input.canonicalize()? {
        return Err("Choose an output path different from the source project.".into());
    }
    Ok(())
}

fn print_csv(csv: &str, output: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = output {
        export::atomic_write(path, |writer| writer.write_all(csv.as_bytes()))?;
        println!("{}", path.display());
    } else {
        io::stdout().lock().write_all(csv.as_bytes())?;
    }
    Ok(())
}

fn run_ingest(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mode = args.get(1).and_then(|arg| arg.to_str()).unwrap_or("");
    let to_strings = |slice: &[OsString]| -> Result<Vec<String>, Box<dyn std::error::Error>> {
        slice
            .iter()
            .map(|s| {
                s.to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "Use UTF-8 CLI arguments.".into())
            })
            .collect()
    };
    let result = match (mode, args.len()) {
        ("sniff", 3) => ingest::sniff(Path::new(&args[2]))?,
        ("verify", 3) => ingest::verify(Path::new(&args[2]))?,
        ("fetch", n) if n >= 4 => ingest::companion::fetch_cli(&to_strings(&args[2..])?)?,
        ("extract", n) if n >= 3 => ingest::companion::extract(&to_strings(&args[2..])?)?,
        ("geojson" | "gml" | "gpx" | "kml" | "las", 4) => {
            ingest::formats::create(mode, Path::new(&args[2]), Path::new(&args[3]))?
        }
        ("preview", 4) | ("map", 5) => {
            let source = Path::new(&args[2]);
            let recipe =
                experiment::read_json(Path::new(&args[3]), ingest::SOURCE_LIMIT, "mapping recipe")?;
            if mode == "preview" {
                ingest::preview(source, &recipe, 20)?
            } else {
                ingest::create(source, &recipe, Path::new(&args[4]))?
            }
        }
        _ => return Err("See palikoi ingest --help for the available commands.".into()),
    };
    print_experiment(&result, None)
}

fn run_geochron(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mode = args.get(1).and_then(|arg| arg.to_str()).unwrap_or("");
    let read = |arg: &OsStr| experiment::read_json(Path::new(arg), 40_000_000, "geochronology");
    let (result, destination) = match (mode, args.len()) {
        ("summary", 4 | 5) => {
            let pack = packs::Pack::open(Path::new(&args[2]))?;
            let layer = args[3].to_str().ok_or("Enter the dated point layer ID.")?;
            let filter = args
                .get(4)
                .map(|path| read(path))
                .transpose()?
                .unwrap_or_else(|| json::Value::object([]));
            (geochronology::summary(&pack, layer, &filter)?, None)
        }
        ("luhf-pack", 4 | 5) => {
            let pack = packs::Pack::open(Path::new(&args[2]))?;
            let layer = args[3].to_str().ok_or("Enter the Lu–Hf point layer ID.")?;
            (geochronology::luhf_pack(&pack, layer)?, args.get(4))
        }
        ("replay", 3) => (geochronology::replay(&read(&args[2])?)?, None),
        ("weighted" | "compare" | "concordia" | "luhf", 3 | 4) => {
            let path = Path::new(&args[2]);
            let report = if mode == "luhf"
                && path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
            {
                geochronology::luhf_csv(
                    &experiment::read_json_text(path, 40_000_000, "Lu–Hf measurement")?,
                    &path.display().to_string(),
                )?
            } else {
                let request = read(&args[2])?;
                match mode {
                    "weighted" => geochronology::weighted(&request)?,
                    "compare" => geochronology::compare(&request)?,
                    "concordia" => geochronology::concordia(&request)?,
                    _ => geochronology::luhf(&request)?,
                }
            };
            (report, args.get(3))
        }
        _ => return Err("See palikoi geochron --help for the available commands.".into()),
    };
    print_experiment(&result, destination.map(Path::new))
}

fn run_experiment(
    request: &json::Value,
    output: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    print_experiment(&calculate_experiment(request)?, output)
}

fn calculate_experiment(request: &json::Value) -> Result<json::Value, String> {
    experiment::run(request, &experiment_packs(request)?)
}

fn experiment_packs(request: &json::Value) -> Result<Vec<packs::Pack>, String> {
    if experiment::needs_packs(request) {
        open_registered_packs()
    } else {
        Ok(Vec::new())
    }
}

fn open_registered_packs() -> Result<Vec<packs::Pack>, String> {
    packs::open_manifests(&packs::configured_manifests()?)
}

fn print_experiment(
    result: &json::Value,
    output: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(output) = output {
        experiment::save(output, result)?;
        println!("{}", output.display());
    } else {
        println!("{}", result.encode());
    }
    Ok(())
}
