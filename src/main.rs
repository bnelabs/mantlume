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
mod science;
mod sulfate;
mod thermal;
mod whole_rock;

#[cfg(target_os = "macos")]
mod native;

use crystal::Crystal;
use export::{Format, save};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const HELP: &str = "\
TelluDeck — offline geochemistry workbench

  telludeck                              Open the macOS workspace
  telludeck simulate [--input JSON] [--frames N] [--output FILE]
  telludeck experiment INPUT.json [RESULT.json]   Run aqueous, igneous or metamorphic scenarios
  telludeck whole-rock ASSAY.csv PATH.json [RESULT.json]   Import an assay and solve phase equilibria
  telludeck phase-diagram PATH.json [RESULT.json]   Sample P–T sections and sweep water and ferric Fe
  telludeck project assays               List local assay selections and their sources
  telludeck project save SETUP.json PROJECT.json    Bind a survey polygon, assay and simulation
  telludeck project open PROJECT.json [REPLAY.json]   Verify the saved records and recalculate offline
  telludeck samples FILE.csv             Validate and list georeferenced sample records
  telludeck sources                      Show the bundled scientific source manifest
  telludeck atlas verify PACK             Validate an extracted pack and show its layers
  telludeck atlas inspect PACK LAT LON    Read source features and grid values at a coordinate
  telludeck atlas feature PACK LAYER ID   Read the publisher attributes of one feature
  telludeck atlas list                    List packs configured in the local atlas
  telludeck mcp                          Start the local MCP stdio service
  telludeck --version

Output formats: CSV, XLSX, PDF, JSON, AVI and OBJ.
";

fn main() {
    if let Err(err) = execute(std::env::args_os().skip(1).collect()) {
        eprintln!("TelluDeck: {err}");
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
        Some("--version" | "-V") => println!("TelluDeck {}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => print!("{HELP}"),
        Some("sources") => println!("{}", agent::sources().encode()),
        Some("mcp") => agent::serve()?,
        Some("atlas") => {
            let subcommand = arguments.get(1).and_then(|argument| argument.to_str());
            let result = match (subcommand, arguments.len()) {
                (Some("verify"), 3) => packs::Pack::open(Path::new(&arguments[2]))?.metadata(),
                (Some("inspect"), 5) => {
                    let number = |index: usize| -> Result<f64, Box<dyn std::error::Error>> {
                        Ok(arguments[index]
                            .to_str()
                            .ok_or("Expected a numeric coordinate.")?
                            .parse()?)
                    };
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
                _ => {
                    return Err(
                        "Use atlas verify, atlas inspect, atlas feature, or atlas list. See --help.".into(),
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
                _ => {
                    return Err(
                        "Use project assays, project save or project open. See --help.".into(),
                    );
                }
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
        _ => return Err("Unknown command. Run telludeck --help.".into()),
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
