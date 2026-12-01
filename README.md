# Mantlume

**An offline geochemistry and planetary atlas workbench in Rust.**

Explore Earth in geological context, compare it with the Moon and Mars, and carry a measured water sample through a reproducible mineral reaction. Mantlume runs as a native macOS app and exposes the same solver and atlas lookups to command-line tools and local MCP clients.

![Mantlume’s native Earth atlas with publisher bedrock polygons and an Etna source record](docs/preview.jpg)

## What works in v0.2.0-alpha.1

| Workspace | Capability |
| --- | --- |
| Atlas | Rotate and zoom eight bodies. On Earth, overlay global lithology, plate boundaries, land elevation and ocean bathymetry displays, 2025 earthquakes and historical significant-eruption locations. Inspect mapped units on the Moon and Mars, lunar structures and named planetary features. |
| Offline packs | Install eight optional packs with global source geology and quantitative elevation for Earth, the Moon and Mars, plus Geoscience Australia’s national units and structures. Toggle layers and inspect original survey records and grid values at coordinates. |
| Simulation | Edit a buffered calcite scenario, run activity-corrected aqueous speciation and nonlinear dissolution or precipitation, then scrub the computed trajectory. |
| Crystals | Orbit a published calcite unit cell and its carbonate group in a 3D viewer. Switch to a labeled sketch or export the conventional cell as OBJ. |
| Import and export | Bring local CSV samples and georeferenced display images into a session. Export Excel, CSV, PDF, reproducible JSON, AVI or OBJ. |
| Automation | Run the CLI or use local MCP tools for place search, map-unit lookup, crystal coordinates, source discovery and simulation. |

The base app retains the whole-body overview products. The separate packs provide original publisher GIS geometry and attributes. Earth’s global bedrock map was compiled for 1:20 million to 1:35 million. The Australian survey adds 1:1 million mapping with named units. Finer formation coverage, terrain and measurement archives have published acceptance criteria. The calcite model uses fixed pH and ionic strength at 25 °C. [Get the app and packs](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0-alpha.1) · [Coverage goals](docs/wiki/Coverage-Goals.md) · [Model and validation](docs/wiki/Methods.md)

## Start on macOS

The downloadable build targets Apple Silicon on macOS 13 and later. The alpha archive carries an ad hoc signature. Build locally with stable Rust and the macOS SDK, or use the archive and SHA-256 checksum. [Releases](https://github.com/bnelabs/mantlume/releases)

```sh
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/mantlume.XXXXXX")
CARGO_TARGET_DIR="$build_dir" cargo build --release --locked --offline
"$build_dir/release/mantlume"
```

The Rust package has zero third-party crates. AppKit, Core Graphics and ImageIO provide the native window, drawing and image decoding. Core atlas data, the solver and exports run offline. The browser architecture is deferred.

## Workbench reference

- [Quick start and sample import](docs/wiki/Quick-Start.md)
- [Bundled data, limitations and provider inventory](docs/wiki/Data.md)
- [Offline pack installation and format](docs/wiki/Atlas-Packs.md)
- [Coverage goals and acceptance checks](docs/wiki/Coverage-Goals.md)
- [Scientific methods and numerical checks](docs/wiki/Methods.md)
- [Expert workflows and interpretation](docs/wiki/Research-Workflows.md)
- [MCP and agent integrations](docs/wiki/Agent-Integration.md)
- [Output formats](docs/wiki/Exports.md)
- [Milestones](ROADMAP.md) and [changelog](CHANGELOG.md)

The repository code is public for inspection pending a license choice. Each dataset carries its publisher’s terms and attribution. [Data terms](docs/wiki/Data.md#attribution-and-reuse)
