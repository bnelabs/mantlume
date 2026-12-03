#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod agent;
mod aluminosilicate;
mod aqueous;
mod assistant;
pub mod autodiff;
mod cli;
mod compositional;
mod cross_section;
mod crystal;
mod data;
mod diffusion;
mod emulator;
mod experiment;
mod export;
mod geochronology;
mod geometry;
mod geomorphology;
mod gibbs;
mod ingest;
mod json;
mod magma;
mod mars_norm;
mod metabasite;
mod metamorphic;
mod metapelite;
mod numerics;
mod packs;
mod petrology;
mod planetary;
mod project;
mod qa;
mod raster;
mod reference_data;
mod research;
mod scalar_math;
mod science;
mod spatial_stats;
mod spectroscopy;
mod stratigraphy;
mod sulfate;
mod tectonics;
mod thermal;
mod thermobarometry;
mod timescale;
mod toluca_mixing;
mod uq;
mod whole_rock;

pub use ingest::coverage::{CoverageSource, GeographicCoverage};

#[cfg(target_os = "macos")]
mod native;

/// Run Palikoi with the arguments following the executable name.
pub fn run_cli(arguments: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    cli::execute(arguments)
}
