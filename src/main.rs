mod agent;
mod crystal;
mod data;
mod export;
mod geometry;
mod json;
mod raster;
mod science;

#[cfg(target_os = "macos")]
mod native;

use crystal::Crystal;
use export::{Format, save};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const HELP: &str = "\
Mantlume — offline geochemistry workbench

  mantlume                              Open the macOS workspace
  mantlume simulate [--input JSON] [--frames N] [--output FILE]
  mantlume samples FILE.csv             Validate and list georeferenced sample records
  mantlume sources                      Show the bundled scientific source manifest
  mantlume mcp                          Start the local MCP stdio service
  mantlume --version

Output formats: CSV, XLSX, PDF, JSON, AVI and OBJ.
";

fn main() {
    if let Err(err) = execute(std::env::args_os().skip(1).collect()) {
        eprintln!("Mantlume: {err}");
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
        Some("--version" | "-V") => println!("Mantlume {}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => print!("{HELP}"),
        Some("sources") => println!("{}", agent::sources().encode()),
        Some("mcp") => agent::serve()?,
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
        _ => return Err("Unknown command. Run mantlume --help.".into()),
    }
    Ok(())
}
