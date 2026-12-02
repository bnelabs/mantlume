# Palikoi

**An offline geoscience workbench for maps, measurements and reproducible simulations.**

Palikoi (PAH-li-koy) takes its name from the twin gods of Sicily's volcanic springs. The first releases carried the Mantlume name. [Diodorus Siculus, *Library of History*, 11.89](https://penelope.uchicago.edu/Thayer/E/Roman/Texts/Diodorus_Siculus/11D*.html#89)

[Windows and Linux CLI/MCP preview](https://github.com/bnelabs/palikoi/releases/tag/v0.9.0-alpha.7) · [Latest stable macOS release](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0)

**An offline geochemistry and planetary atlas workbench in Rust.**

Explore Earth, the Moon and Mars in geological context. Start from a mapped specimen and measured chemistry, then replay its mineral evolution with the survey and assay records intact. Palikoi runs as a native macOS app with a matching CLI and local MCP tools.

![Palikoi’s local macOS preview, with the Earth atlas and Etna source record](docs/preview.jpg)

*Local macOS preview.*

## What works in v0.5.0

| Workspace | Capability |
| --- | --- |
| Atlas | Rotate and zoom eight bodies. On Earth, overlay global lithology, plate boundaries, land elevation and ocean bathymetry displays, 2025 earthquakes and historical significant-eruption locations. Inspect mapped units on the Moon and Mars, lunar structures and named planetary features. |
| Offline packs | Install optional global geology and elevation for Earth, the Moon and Mars, plus finer surveys for Australia, Ireland, the United Kingdom, Hawaiʻi, Ontario Grenville, Apollo 15 and Curiosity's landing region. Inspect unit names, structures and grid values at coordinates. |
| Simulation | Compare calcite kinetics, sulfate equilibrium, trace-element redistribution and the Jake_M APXS norm. Explore metapelite phase diagrams and calibrated amphibolite equilibria. Follow the Whetstone Lake specimen through burial, heat transport, phase changes and fluid or melt extraction. |
| Crystals | Orbit a published calcite unit cell and its carbonate group in a 3D viewer. Switch to a labeled sketch or export the conventional cell as OBJ. |
| Import and export | Bring local CSV samples, whole-rock assays and georeferenced images into a session. Export reproducible whole-rock JSON with phase amounts and oxide balances. Other workspaces also export Excel, CSV, PDF, AVI and OBJ. |
| Projects | Select a georeferenced assay and a containing survey unit. Save the source records, model inputs and result together, then import the project to verify and repeat the simulation offline. |
| Automation | Run the CLI manually or connect a signed-in local MCP harness to inspect data, propose scenario inputs and call the same simulation engine. |

The base app includes whole-body overview products. Install survey packs for finer geology and named formations. Open **Simulation → Whole-rock equilibrium** for a standalone assay, then choose **Phase diagram** to inspect phase fields, boundary brackets and composition sweeps. Install the Ontario Grenville pack to run **Simulation → Compare scenarios → Whetstone Lake burial and extraction**. The release includes two saved Whetstone projects and an independent verification report. [Current app and Ontario pack](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0) · [Apollo 15 and Curiosity packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.1) · [Additional Earth surveys](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2) · [Global packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.1)

## Start on macOS

The downloadable build targets Apple Silicon on macOS 13 and later. The archive carries an ad hoc signature. Build locally with stable Rust and the macOS SDK, or use the archive and SHA-256 checksum. [Releases](https://github.com/bnelabs/palikoi/releases)

```sh
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi.XXXXXX")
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
- [Whetstone Lake field comparison](docs/wiki/Whetstone-Lake.md)
- [Whetstone Lake burial, exhumation and extraction](docs/wiki/Coupled-Transect.md)
- [Acebuches amphibolite equilibrium](docs/wiki/Metabasite.md)
- [Map to assay and offline projects](docs/wiki/Projects.md)
- [Apollo 15 and Curiosity regional projects](docs/wiki/Planetary-Projects.md)
- [Manual and AI-assisted scenario experiments](docs/wiki/Scenario-Experiments.md)
- [Expert workflows and interpretation](docs/wiki/Research-Workflows.md)
- [MCP and agent integrations](docs/wiki/Agent-Integration.md)
- [Output formats](docs/wiki/Exports.md)
- [Milestones](ROADMAP.md) and [changelog](CHANGELOG.md)

The repository code is public for inspection pending a license choice. Each dataset carries its publisher’s terms and attribution. [Data terms](docs/wiki/Data.md#attribution-and-reuse)
