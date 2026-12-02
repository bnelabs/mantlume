mod agent;
mod aluminosilicate;
mod crystal;
mod data;
mod experiment;
mod export;
mod geometry;
mod json;
mod mars_norm;
mod metabasite;
mod metamorphic;
mod metapelite;
mod packs;
mod petrology;
mod project;
mod raster;
mod reference_data;
mod scalar_math;
mod science;
mod sulfate;
mod thermal;
mod timescale;
mod toluca_mixing;
mod whole_rock;

#[cfg(target_os = "macos")]
mod native;

use crystal::Crystal;
use export::{Format, save};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "\
Palikoi — offline geoscience workbench

  palikoi                              Open the workspace on macOS or show CLI usage
  palikoi simulate [--input JSON] [--frames N] [--output FILE]
  palikoi experiment INPUT.json [RESULT.json]   Run aqueous, igneous or metamorphic scenarios
  palikoi whole-rock ASSAY.csv PATH.json [RESULT.json]   Import an assay and solve phase equilibria
  palikoi phase-diagram PATH.json [RESULT.json]   Sample P–T sections and sweep water and ferric Fe
  palikoi project assays               List local assay selections and their sources
  palikoi project save SETUP.json PROJECT.json    Bind a survey polygon, assay and simulation
  palikoi project open PROJECT.json [REPLAY.json]   Verify the saved records and recalculate offline
  palikoi project migrate PROJECT.json PINNED.json  Verify and write a content-pinned project
  palikoi project upgrade-model PROJECT.json PORTABLE.json
                                                    Verify and calculate a new portable metapelite project
  palikoi project export-transect PROJECT.json [--table trajectory|phases|components] [OUTPUT.csv]
                                         Verify and export a coupled transect table
  palikoi project export-paper PROJECT.json [EVIDENCE.json] [--radius-km KM]
                                         Verify manuscript evidence and collect local study data
  palikoi study read LOCATION.json [EVIDENCE.json]
  palikoi study preview PROJECT.json WATER_G_PER_100G_DRY [PREVIEW.json]
  palikoi study execute PROJECT.json PREVIEW.json APPROVED_SHA256 [RECEIPT.json]
  palikoi study replay RECEIPT.json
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

fn main() {
    if let Err(err) = execute(std::env::args_os().skip(1).collect()) {
        eprintln!("Palikoi: {err}");
        std::process::exit(1);
    }
}

fn execute(arguments: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let command = arguments.first().and_then(|arg| arg.to_str());
    match command {
        None if arguments.is_empty() => {
            #[cfg(target_os = "macos")]
            native::launch()?;
            #[cfg(not(target_os = "macos"))]
            print!("{HELP}");
        }
        Some("--version" | "-V") => println!("Palikoi {}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => print!("{HELP}"),
        Some("sources") => println!("{}", agent::sources().encode()),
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
        Some("mcp") => agent::serve()?,
        Some("atlas") => {
            let subcommand = arguments.get(1).and_then(|argument| argument.to_str());
            let number = |index: usize| -> Result<f64, Box<dyn std::error::Error>> {
                Ok(arguments[index]
                    .to_str()
                    .ok_or("Expected a numeric coordinate.")?
                    .parse()?)
            };
            let result = match (subcommand, arguments.len()) {
                (Some("verify"), 3) => packs::Pack::open(Path::new(&arguments[2]))?.verify()?,
                (Some("verify"), 5) if arguments[3] == "--preset" => {
                    let id = arguments[4].to_str().ok_or("Expected a catalog pack ID.")?;
                    let preset = packs::catalog::PRESETS
                        .iter()
                        .find(|preset| preset.id == id)
                        .ok_or_else(|| {
                            format!("Unknown atlas catalog pack {id}. Run palikoi atlas catalog.")
                        })?;
                    preset.open(Path::new(&arguments[2]))?.verify()?
                }
                (Some("reconstruct"), 4) => {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let request = experiment::read_json(
                        Path::new(&arguments[3]),
                        2_000_000,
                        "plate point request",
                    )?;
                    pack.reconstruction_model()?
                        .reconstruct(&request, pack.content_pin())?
                }
                (Some("plate-topology"), 4 | 5)
                    if arguments.get(4).is_none_or(|arg| arg == "--geometry") =>
                {
                    let pack = packs::Pack::open(Path::new(&arguments[2]))?;
                    let age = arguments[3]
                        .to_str()
                        .ok_or("Expected a whole-Ma age.")?
                        .parse()?;
                    pack.reconstruction_model()?.topology_report(
                        age,
                        arguments.len() == 5,
                        pack.content_pin(),
                    )?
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
                (Some("import-source"), 6 | 7 | 10 | 11) => {
                    let product = packs::public_data::product(
                        arguments[2]
                            .to_str()
                            .ok_or("Expected a public product ID.")?,
                    )?;
                    let id = arguments[5].to_str().ok_or("Expected a pack ID.")?;
                    let extras = &arguments[6..];
                    let request_start = extras.iter().position(|value| value == "--request");
                    let (row, request) = extras.split_at(request_start.unwrap_or(extras.len()));
                    if row.len() > 1 || (!request.is_empty() && request.len() != 4) {
                        return Err(
                            "Use an optional atlas row and --request REGION COUNT OFFSET.".into(),
                        );
                    }
                    let record = row
                        .first()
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
                    let query = if let [_, region, count, offset] = request {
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
                    .metadata()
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
                    packs::Pack::open(Path::new(&arguments[2]))?.inspect(latitude, longitude)
                }
                (Some("list"), 2) => json::Value::Array(
                    packs::configured_manifests()?
                        .iter()
                        .map(|path| packs::Pack::open(path).map(|pack| pack.metadata()))
                        .collect::<Result<_, _>>()?,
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
                    let layer = pack
                        .layers
                        .iter()
                        .find(|layer| layer.id == id)
                        .ok_or_else(|| format!("Pack {} has no layer {id}.", pack.id))?;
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
                    packs::subsurface::install(Path::new(&arguments[2]))?.metadata()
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
            if request.get("format").and_then(json::Value::text) != Some(metapelite::FORMAT) {
                return Err(format!("Use a {} input.", metapelite::FORMAT).into());
            }
            let path = calculate_experiment(&request)?;
            let diagram = metapelite::diagram::Diagram::from_path(&path)?;
            let sections = diagram
                .sections
                .iter()
                .map(|&section| diagram.calculate(section))
                .collect::<Result<Vec<_>, _>>()?;
            print_experiment(&diagram.report(&sections)?, arguments.get(2).map(Path::new))?;
        }
        Some("project") => {
            let installed: Vec<_> = agent::atlas_packs()?.iter().collect();
            match (
                arguments.get(1).and_then(|arg| arg.to_str()),
                arguments.len(),
            ) {
                (Some("assays"), 2) => print_experiment(&project::assays(&installed), None)?,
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
                (Some("export-transect"), 3..=6) => {
                    use project::transect_csv::Table;

                    let input = Path::new(&arguments[2]);
                    let (table, output) = match &arguments[3..] {
                        [] => (None, None),
                        [path] if path != "--table" => (None, Some(path)),
                        [flag, table, path @ ..] if flag == "--table" => (Some(table), path.first()),
                        [path, flag, table] if flag == "--table" => (Some(table), Some(path)),
                        _ => return Err("Use project export-transect PROJECT.json [--table trajectory|phases|components] [OUTPUT.csv].".into()),
                    };
                    let table = match table {
                        Some(table) => {
                            Table::parse(table.to_str().ok_or("Expected a CSV table name.")?)?
                        }
                        None => Table::Trajectory,
                    };
                    let output = output.map(Path::new);
                    if let Some(path) = output {
                        distinct_project_output(input, path)?;
                    }
                    let document = project::read(input)?;
                    let csv = project::transect_csv::export(&document, &installed, table)?;
                    print_csv(&csv, output)?;
                }
                (Some("export-paper"), 3..=6) => {
                    let input = Path::new(&arguments[2]);
                    let (output, radius) =
                        match &arguments[3..] {
                            [] => (None, None),
                            [output] => (Some(output), None),
                            [flag, radius] if flag == "--radius-km" => (None, Some(radius)),
                            [output, flag, radius] if flag == "--radius-km" => {
                                (Some(output), Some(radius))
                            }
                            _ => return Err(
                                "Use export-paper PROJECT.json [EVIDENCE.json] [--radius-km KM]."
                                    .into(),
                            ),
                        };
                    let radius = radius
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
                    if let Some(output) = output {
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
        Some("study") => {
            use project::study;
            let installed: Vec<_> = agent::atlas_packs()?.iter().collect();
            let (value, output) = match (
                arguments.get(1).and_then(|arg| arg.to_str()),
                arguments.len(),
            ) {
                (Some("read"), 3 | 4) => (
                    study::read(
                        &experiment::read_request(Path::new(&arguments[2]))?,
                        &installed,
                    )?,
                    arguments.get(3),
                ),
                (Some("preview"), 4 | 5) => (
                    study::approval_preview(
                        &project::read(Path::new(&arguments[2]))?,
                        arguments[3]
                            .to_str()
                            .ok_or("Enter the proposed amount of retained water.")?
                            .parse()?,
                        &installed,
                    )?,
                    arguments.get(4),
                ),
                (Some("execute"), 5 | 6) => {
                    let project = project::read(Path::new(&arguments[2]))?;
                    let preview = project::read(Path::new(&arguments[3]))?;
                    let approved = arguments[4]
                        .to_str()
                        .ok_or("Enter the approved preview SHA-256.")?;
                    if experiment::label(&preview, "plan_sha256")? != approved {
                        return Err("The preview file has a different SHA-256.".into());
                    }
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
                (Some("replay"), 3) => (
                    study::replay(&project::read(Path::new(&arguments[2]))?, &installed)?,
                    None,
                ),
                _ => {
                    return Err(
                        "Use study read, preview, execute or replay. See palikoi --help.".into(),
                    );
                }
            };
            if let Some(output) = output {
                study::save(Path::new(output), &value)?;
            } else {
                println!("{}", value.encode());
            }
        }
        Some("simulate") => {
            let mut frames = 81;
            let mut input = None;
            let mut output = None;
            let mut pairs = arguments.iter().skip(1);
            while let Some(option) = pairs.next() {
                let value = pairs.next().ok_or("Missing value after option.")?;
                match option.to_str() {
                    Some("--frames") => {
                        frames = value.to_str().ok_or("Invalid frame count.")?.parse()?
                    }
                    Some("--input") => input = Some(PathBuf::from(value)),
                    Some("--output") => output = Some(PathBuf::from(value)),
                    _ => return Err(format!("Unknown option {}.", option.to_string_lossy()).into()),
                }
            }
            let scenario = if let Some(path) = input {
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
            if let Some(path) = output {
                let format = Format::for_path(&path)?;
                save(&path, format, &run, &Crystal::calcite())?;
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

fn run_experiment(
    request: &json::Value,
    output: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    print_experiment(&calculate_experiment(request)?, output)
}

fn calculate_experiment(request: &json::Value) -> Result<json::Value, String> {
    let packs = if experiment::needs_packs(request) {
        agent::atlas_packs()?
    } else {
        &[]
    };
    experiment::run(request, packs)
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
