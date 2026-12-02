# Palikoi

**An offline geoscience workbench for maps, measurements and reproducible simulations.**

**[Download Palikoi v0.9.0-alpha.8](https://github.com/bnelabs/palikoi/releases/tag/v0.9.0-alpha.8)** for testing on macOS, Windows and Linux. This is a work-in-progress prerelease. GitHub’s **Latest** badge points to [v0.5.0, the stable macOS archive](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0).

Palikoi (PAH-li-koy) takes its name from Sicily’s twin gods of volcanic springs. The first releases carried the Mantlume name.

> To those who lit the way by asking, and those who will ask again.

Explore Earth, the Moon and Mars through geology, terrain, geophysics, fossils and sample chemistry. Inspect the source behind a layer, link supported measurements to a calculation, and reopen or export the study with its evidence intact. Palikoi runs as a native macOS app with a matching CLI and local MCP tools for agent-assisted research.

![Palikoi’s local macOS preview, with the Earth atlas and Etna source record](docs/preview.jpg)

*Palikoi macOS preview.*

[Start on macOS](#start-on-macos) · [Downloads and first launch](docs/wiki/Downloads.md)

## Workbench features

| Workspace | Capability |
| --- | --- |
| Atlas | Rotate and zoom eight bodies. On Earth, overlay global lithology, plate boundaries, land elevation and ocean bathymetry displays, 2025 earthquakes and historical significant-eruption locations. Inspect mapped units on the Moon and Mars, lunar structures and named planetary features. |
| Offline packs | Install optional global geology and elevation for Earth, the Moon and Mars, plus finer surveys for Australia, Ireland, the United Kingdom, Hawaiʻi, Ontario Grenville, Apollo 15 and Curiosity's landing region. Inspect unit names, structures and grid values at coordinates. |
| Simulation | Compare calcite kinetics, sulfate equilibrium, trace-element redistribution and the Jake_M APXS norm. Explore metapelite phase diagrams and calibrated amphibolite equilibria. Follow the Whetstone Lake specimen through burial, heat transport, phase changes and fluid or melt extraction. |
| Crystals | Orbit a published calcite unit cell and its carbonate group in a 3D viewer. Switch to a labeled sketch or export the conventional cell as OBJ. |
| Import and export | Bring local CSV samples, whole-rock assays and georeferenced images into a session. Export reproducible whole-rock JSON with phase amounts and oxide balances. Other workspaces also export Excel, CSV, PDF, AVI and OBJ. |
| Projects | Select a georeferenced assay and a containing survey unit. Save the source records, model inputs and result together, then import the project to verify and repeat the simulation offline. |
| Automation | Run the CLI manually or connect a signed-in local MCP harness to inspect data, propose scenario inputs and call the same simulation engine. |

The base app includes whole-body overview products. Install survey packs for finer geology and named formations. Open **Simulation → Whole-rock equilibrium** for a standalone assay, then choose **Phase diagram** to inspect phase fields, boundary brackets and composition sweeps. Install the Ontario Grenville pack to run **Simulation → Compare scenarios → Whetstone Lake burial and extraction**. The v0.5.0 archive includes two saved Whetstone projects and an independent verification report. [Ontario pack and projects](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0) · [Apollo 15 and Curiosity packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.1) · [Additional Earth surveys](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2) · [Global packs](https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.1)

## Start on macOS

The downloadable build targets Apple Silicon on macOS 13 and later. The archive carries an ad hoc signature. Build locally with stable Rust and the macOS SDK, or use the archive and SHA-256 checksum. [Releases](https://github.com/bnelabs/palikoi/releases)

```sh
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi.XXXXXX")
CARGO_TARGET_DIR="$build_dir" cargo build --release --locked --offline
"$build_dir/release/palikoi"
```

The Rust package has zero third-party crates. AppKit, Core Graphics and ImageIO provide the native window, drawing and image decoding. The macOS app uses Foundation for optional imagery requests. Core atlas data, the solver and exports run offline. The browser architecture is deferred.

The preview includes a searchable inventory of 500 Earth and planetary researchers and 155 linked datasets, and conservative mixing of two published Nevado de Toluca assays. The separately built Palikoi Paper companion exports editable Harvard-style manuscripts in Word and PDF. Use **Data sources** to find literature, collect NASA PDS or Australian survey records, or install the pinned zircon-age pack. The atlas includes EarthByte reconstructions to 410 Ma, the ICS timescale, New Jersey borehole sections and focused planetary imagery, including HiRISE at Gale and Jezero. [Research papers](docs/wiki/Research-Papers.md) · [Literature and public databases](docs/wiki/Literature-Sources.md) · [Subsurface sections](docs/wiki/Atlas-Packs.md#subsurface-sections) · [Compatibility](docs/wiki/Compatibility.md)

The Earth atlas can open selectable Macrostrat formations, PBDB fossil collections and BGS borehole records, plus regional engineering geology, USGS fault traces, BRITROCKS thin sections, ASTER mineral-group displays and two pinned Anatolia–Iran GEOROC files. Reopen downloaded records through the map, CLI and local MCP server. [Earth publisher presets](docs/wiki/Literature-Sources.md#earth-survey-fossil-and-engineering-presets) · [Earth map displays](docs/wiki/Data.md#earth-site-imagery)

In the **Study** workspace, start with the pinned West Buchan assay, inspect the independent source records, preview a retained-water change, and save a cited, replayable sensitivity receipt. Dorset and Balfour exercise the same inspector for fossil correlation and measured heat flow. [Study workflow](docs/wiki/Study-Workspace.md)

## Workbench reference

- [Quick start and sample import](docs/wiki/Quick-Start.md)
- [Bundled data, limitations and provider inventory](docs/wiki/Data.md)
- [Offline pack installation and format](docs/wiki/Atlas-Packs.md)
- [Literature screening, public databases and dated sample imports](docs/wiki/Literature-Sources.md)
- [Geological age context and linked transect timeline](docs/wiki/Geological-Timescale.md)
- [Earth plate reconstruction and software verification](docs/wiki/Plate-Reconstruction.md)
- [Coverage goals and acceptance checks](docs/wiki/Coverage-Goals.md)
- [Scientific methods and numerical checks](docs/wiki/Methods.md)
- [Whetstone Lake field comparison](docs/wiki/Whetstone-Lake.md)
- [Whetstone Lake burial, exhumation and extraction](docs/wiki/Coupled-Transect.md)
- [West Buchan transect and sensitivity](docs/wiki/Buchan-Transect.md)
- [Amphibolite capsule benchmarks](docs/wiki/Metabasite.md)
- [Map to assay and offline projects](docs/wiki/Projects.md)
- [Apollo 15 and Curiosity regional projects](docs/wiki/Planetary-Projects.md)
- [Manual and AI-assisted scenario experiments](docs/wiki/Scenario-Experiments.md)
- [Expert workflows and interpretation](docs/wiki/Research-Workflows.md)
- [MCP and agent integrations](docs/wiki/Agent-Integration.md)
- [Project, CLI and MCP compatibility](docs/wiki/Compatibility.md)
- [Release data provenance and reuse terms](docs/wiki/Release-Data.md)
- [Output formats](docs/wiki/Exports.md)
- [Milestones](ROADMAP.md) and [changelog](CHANGELOG.md)

Palikoi-authored software and documentation are licensed under Apache 2.0, which permits educational and commercial use under the same terms. Bundled and optional third-party data, imagery, calibration materials and libraries retain their respective terms and attribution. [Software license](LICENSE) · [Notices](NOTICE) · [Data and redistribution terms](docs/wiki/Release-Data.md)
