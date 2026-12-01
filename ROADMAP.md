# Mantlume roadmap

Mantlume uses [Semantic Versioning](https://semver.org/). The 0.x series allows evolving contracts. Changes in models, data snapshots, supported formats and migrations are recorded with each release.

| Release | Milestone | Acceptance evidence |
| --- | --- | --- |
| **0.1.0-alpha.1** | Offline macOS atlas and geochemistry workbench | Orbit and query global Earth, lunar and Martian layers, open other available body overviews, complete a bounded calcite benchmark, inspect the published crystal, verify import, exports and MCP. |
| **0.2.0-alpha.1** | Source geology and numerical terrain packs | Publish and validate original worldwide GSC bedrock domains, national Australian formations and structures, USGS Moon and Mars geological maps and an independent numerical terrain grid for each body. Record remaining gaps as measurable issues. |
| **0.2.0-alpha.2** | Finer Earth surveys and source-backed experiments | Publish reproducible survey packs for the Republic of Ireland, the United Kingdom and Hawaiʻi, and verify named units against the original GIS. Run the same thermal water–calcite comparison via the app, CLI and MCP, with pinned terrain and geology where used. |
| **0.2.0-alpha.3** | Sulfate equilibrium and igneous trace redistribution | Verify aqueous and solid balances for four sulfate phases and compare three modal trace partition models with actual Apollo and experimental laboratory inputs. |
| **0.2.0** | Earth-first global and regional data packs | Version formation and continental geology polygons, terrain and seafloor grids, structural geology, multiyear hazards and lab assays. Preserve coordinate systems, temporal coverage, canonical sample IDs, source legends, resolution, attribution and gap flags. Validate across multiple continents and a regional GIS reference. Provide offline pack import and optional catalog acquisition. |
| **0.2.x** | Deeper Moon and Mars packs, followed by other mapped bodies | Add scientific DEMs, contacts, structures, footprints and selected spectral and mission measurements. Validate known points and reprojections with original GIS. Extend coverage manifests to Mercury, Venus, Io, Ceres, Vesta and suitable small bodies while keeping measured site and swath extents explicit. |
| **0.3.0** | Calibrated petrology and plate reconstruction | Compare pressure–temperature–composition phase equilibria to a pinned reference and held-out LEPR experiments. Quantify phase-presence, appearance brackets, mass balance and melt-composition errors. Reconstruct topology and rotations against an independently pinned GPlates baseline. |
| **0.4.0** | Scientific visualization and interoperability | Integrate terrain tiles and depth-aware cross-sections where measurements support them. Add more verified CIF structures, molecule formats and compressed spatial animation export. Validate model-to-view correspondence and accessibility on supported platforms. |
| **0.5.0** | Coupled geochemical transport | Compare adaptive geochemical transport against laboratory columns or well-constrained field observations. Verify elemental conservation, convergence, boundary-condition handling and performance at documented scales. |
| **0.6.0** | Validated scientific emulators | Export versioned case sweeps, train optional surrogate models with reproducible splits, and report error and uncertainty against held-out valid simulations and independent observations. Make the domain and unsupported predictions inspectable. |
| **1.0.0** | Stable research release | Publish maintained project and MCP contracts, data manifests, platform tests and reviewable scientific benchmarks. Evaluate a browser target and dependency changes independently. |

## Publication and data priorities

Earth has priority for new data packs and modeling. Planetary coverage advances by source quality, starting with the Moon and Mars. Layer coverage and current build status are published in the [data inventory](docs/wiki/Data.md). Each remaining layer family has a linked [coverage goal](docs/wiki/Coverage-Goals.md) with a source and measurable acceptance criteria. A bundle records source, version, body, coordinate reference, geometry, native scale, units, analytical method, uncertainty, temporal coverage, redistribution terms and transformations as applicable.

An offline project can open with its pinned packs and reproduce its calculations. Large rasters, regional polygons and mission observations belong in explicit optional packs. A pack may use standalone files or an optional external database adapter. The installation should retain the ability to work with local files alone.

A scientific release identifies the model, calibration, parameter domain and validation case. Geographic proximity guides joins and exploration. Models consume measured or explicit state variables, and each use of a mapped class as a model input needs an independently justified mapping.
