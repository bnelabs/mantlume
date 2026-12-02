# Changelog

## 0.9.0-alpha.7 · 2026-12-02

- Adopted the Palikoi name. The first Windows and Linux downloads cover the CLI and local MCP server on x64 and ARM64 as a work-in-progress testing preview. Existing project and atlas formats remain supported.

## 0.5.0

- Added a Whetstone Lake layer 3 project linking the measured JFW-26 assay and Flinton Group polygon to a one-dimensional burial and exhumation history.
- Added layered lithostatic pressure, transient conduction and advection, and radiogenic heat production. Each phase calculation uses the component inventory left after the preceding step's fluid and melt extraction.
- Added two saved projects and a verification report with analytical heat solutions, time-step sensitivity and a per-component audit. The native result shows phase modes and final retained, fluid and melt masses.

## 0.3.0

- Added the calibrated Acebuches amphibolite grid for metabasite equilibrium paths, with calcic amphibole, augitic clinopyroxene and melt. Phase volumes, chemistry, balances and unresolved boundaries are included in the JSON.
- Added native, CLI and MCP access and compared the bundled equilibria with the published capsules and 340 independent pressure–temperature evaluations of the reference engine.

## 0.2.1

- Added Apollo 15 and Curiosity regional packs and saved projects. Each links a georeferenced assay to its mapped unit, a source elevation cell and an offline calculation.
- Preserved native 5 m lunar terrain and a native 1 m Martian elevation window, with original product IDs, datums, footprints and missing data.
- Added a dry CIPW calculation for the Jake_M APXS assay and compared its phase weights and plagioclase composition with the published benchmark.

## 0.2.0

- Added a restorable project format with a selected assay, its collection point, the containing geological survey polygon, the model inputs and the calculated result.
- Added native assay and survey selection. The app and CLI recheck the pinned records and repeat the scientific result on import.
- Added the 1:250,000 Ontario Grenville survey pack with 409 source polygons and eight measured Whetstone Lake whole-rock assays. The G2 project binds the original assay to the Flinton Group at its collection site.

## 0.2.0-alpha.7

- Added a live P–T diagram with a path overlay, sampled phase-change brackets, search-limit cells and separate retained-water and ferric-iron sweeps. The native app and CLI export the same diagram data.
- Added predicted solid volume fractions from calibrated Gibbs pressure derivatives alongside the existing phase weights and mass balances.
- Replayed two bulk estimates for each of eight Whetstone Lake specimens and two additional garnet-fractionated bulks. The field comparison records phase mismatches, measured and modeled modes, and microprobe composition residuals for each run.

## 0.2.0-alpha.6

- Added offline Gibbs energy minimization for user-supplied metapelite assays, adjustable retained water and bulk iron oxidation, and editable pressure–temperature or tectonic paths.
- Added whole-rock CSV import in Simulation and the CLI. Runs export coexisting phases, weight percentages, oxide balances, and solid-solution composition coordinates through the app, CLI and MCP.
- Added metapelite calibration and comparison cases against MAGEMin for the Glen Roy mean and five other published pelite compositions.

## 0.2.0-alpha.5

- Added the Glen Roy whole-rock path using the published Durham University XRF mean for Leven Schist. Its offline grid contains 12,231 converged MAGEMin metapelite equilibria, with coexisting mineral, fluid and melt amounts where stable.
- Added mass-balanced interpolation within consistent assemblages and explicit boundary flags where the supporting equilibria differ. The app shows phase amounts along the burial and exhumation path and links the result to the mapped study site.
- Added the same path workflow in the CLI and MCP, with the measured oxide data, modeled bulk, source equilibria and local thin-section comparison in the result.

## 0.2.0-alpha.4

- Added a mapped metamorphic scenario that uses prescribed burial and exhumation, lithostatic pressure and thermal relaxation to calculate andalusite, kyanite and sillimanite equilibrium.
- Bundled the BGS 1:50,000 formation record at the Glen Roy study site and two measured sillimanite modes from the University of Glasgow. Custom cases can bind an exact polygon in an installed Earth atlas pack and supply their own measured mode.
- Added a pressure–temperature phase diagram and path in the native app, with a link back to the atlas site. The same scenario runs offline in the CLI and MCP.

## 0.2.0-alpha.3

- Added coupled equilibrium of gypsum, anhydrite, barite and celestite using pinned USGS PHREEQC constants, aqueous ion pairing and one- or two-water inputs.
- Added batch melting, fractional melting and Rayleigh fractional crystallization with editable mineral modes, element-specific partition coefficients and sensitivity bounds.
- Added a worked igneous input using ten NASA-compendium trace-element concentrations from Apollo 15 sample 15555 and five measured mineral–melt coefficient records from Universität Münster and its collaborators.
- Added editable native examples and matching CLI and MCP tools for the new models.

## 0.2.0-alpha.2

- Added offline survey geology for the Republic of Ireland, the United Kingdom and the eight principal Hawaiian islands. The packs preserve 47,064 original mapped unit records across their three survey footprints.
- Added editable scenario comparison on macOS, a CLI entry point and two local MCP tools. Cases use temperature-dependent aqueous–calcite equilibrium and nonlinear reaction kinetics.
- Added version-pinned formation and structure observations to experiment results. Typed terrain elevation and a prescribed vertical displacement can supply a shallow geothermal case.

## 0.2.0-alpha.1

- Added locally installed atlas packs with independently versioned manifests and publisher-resolution vector data.
- Added Earth bedrock domains, fault and thematic layers, and the separate Antarctic polar representation from GSC Open File 5529.
- Added Geoscience Australia’s 1:1 million mapped units, contacts and structures, with joined stratigraphy, lithology and geological event records.
- Added source polygon, contact and structure layers for both the Moon and Mars from the USGS original GIS archives.
- Added numerical global terrain from NOAA ETOPO2, NASA LOLA and NASA MOLA, with each source's native vertical reference.
- Added exact offline coordinate queries to the app, CLI and MCP, plus a release preparation tool and explicit coverage goals.

## 0.1.0-alpha.1

- Added the native offline Rust workbench and CLI with zero third-party Rust crates.
- Added world-scale Earth imagery, relief displays, GLiM, plate boundaries, earthquake and volcano snapshots, and two reconstructed plate trajectories.
- Added whole-body views of the Moon, Mars, Venus, Mercury, Ceres, Vesta and Io. Added lunar and Martian unit lookup, lunar structures and 14,264 official planetary names.
- Added the buffered calcite reaction, nonlinear kinetics, independent numerical benchmark, crystallographic 3D and sketch views, and scenario replay.
- Added CSV and image import, CSV/XLSX/PDF/JSON/AVI/OBJ exports, stdio MCP, and source-backed field notes.

The alpha establishes the app and its reproducible data contracts. See the [roadmap](ROADMAP.md) for detailed geology packs, calibrated igneous and reactive-transport models, terrain, and scientific visualization milestones.
