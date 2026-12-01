# Mantlume

**An offline geochemistry and planetary atlas workbench in Rust.**

Explore Earth in geological context, compare it with the Moon and Mars, and carry a measured water sample through a reproducible mineral reaction. Mantlume runs as a native macOS app and exposes the same solver and atlas lookups to command-line tools and local MCP clients.

![Mantlume’s native Earth atlas, showing plate boundaries and the Etna inspector](docs/preview.jpg)

## What works in v0.1.0-alpha.1

| Workspace | Capability |
| --- | --- |
| Atlas | Rotate and zoom eight bodies. On Earth, overlay global lithology, plate boundaries, land elevation and ocean bathymetry displays, 2025 earthquakes and historical significant-eruption locations. Inspect mapped units on the Moon and Mars, lunar structures and named planetary features. |
| Simulation | Edit a buffered calcite scenario, run activity-corrected aqueous speciation and nonlinear dissolution or precipitation, then scrub the computed trajectory. |
| Crystals | Orbit a published calcite unit cell and its carbonate group in a 3D viewer. Switch to a labeled sketch or export the conventional cell as OBJ. |
| Import and export | Bring local CSV samples and georeferenced display images into a session. Export Excel, CSV, PDF, reproducible JSON, AVI or OBJ. |
| Automation | Run the CLI or use local MCP tools for place search, map-unit lookup, crystal coordinates, source discovery and simulation. |

The atlas ships whole-body overview products and retains their individual scales and coverage gaps. GLiM is a dominant surface-rock class for 0.5° cells. Lunar and Martian unit lookups use generalized 0.25° display grids. The reaction model has a single mineral, fixed pH and ionic strength, and a temperature of 25 °C. Its inputs come from measurements or explicit user assumptions. [Coverage and source inventory](docs/wiki/Data.md) · [Model and validation](docs/wiki/Methods.md)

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
- [Scientific methods and numerical checks](docs/wiki/Methods.md)
- [Expert workflows and interpretation](docs/wiki/Research-Workflows.md)
- [MCP and agent integrations](docs/wiki/Agent-Integration.md)
- [Output formats](docs/wiki/Exports.md)
- [Milestones](ROADMAP.md) and [changelog](CHANGELOG.md)

The repository code is public for inspection pending a license choice. Each dataset carries its publisher’s terms and attribution. [Data terms](docs/wiki/Data.md#attribution-and-reuse)
