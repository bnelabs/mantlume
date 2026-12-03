# Changelog

## 0.9.1 · 2026-12-03

- Added macOS `.dmg` drag-to-`Applications` installer packaging (`tools/package_macos_dmg.sh`, `.dmg` verification in `tools/verify_macos_preview.py`, and CI preview packaging in `.github/workflows/package-cli-previews.yml`) alongside the existing `.app` `.zip` archive.
- Added direct in-app data acquisition in the Palikoi Import sheet: grab current-view spatial bounds or Türkiye / MTA regional presets directly into `Packs/`, fetch live USGS FDSN seismicity (`usgs-earthquakes`, format `palikoi-usgs-earthquakes/1`) and PBDB fossil records directly inside the app, and ingest arbitrary HTTPS GeoJSON / OGC / ArcGIS JSON URLs without leaving the workbench.
- Added native in-app BYOK and local AI integration (`AI` top-bar button, `Cmd+Shift+A`, `0600` `ai-credentials.json`, OpenAI / Anthropic / Gemini / OpenRouter / Ollama / LM Studio / llama.cpp / vLLM / Custom providers, native Apple Foundation `http::post_json`, and 1-click `Copy MCP config`).
- Removed all legacy prior-brand artifacts, aliases, environment fallbacks, preferences migrations, and wording across the repository.
- Upgraded CI and Linux packaging baselines from Ubuntu 22.04 to Ubuntu 24.04 (`glibc` 2.39) and resolved cross-platform Clippy `-D warnings` errors on Linux and Windows.

## 0.9.0 · 2026-12-03

- Added pure-Rust cross-disciplinary consistency auditor (`src/research/consistency.rs`: `palikoi research audit-consistency` / `audit_study_consistency`, format `palikoi-consistency-audit/1`) quantifying `verified_agreements`, moderate/major `quantitative_tensions`, `unmodeled_degrees_of_freedom`, `ranked_falsifiable_next_steps`, and `consistency_svg` across $P$–$T$ vs. thermochronology, Bouguer gravity vs. section restoration, paleomagnetism vs. EarthByte/APWP paleolatitude, isotopic water–rock exchange vs. dry petrology, fault slip tendency $T_s$ vs. seismicity, geochronology vs. mapped stratigraphy, thermal vs. lithostatic $P$–$T$, geodesy vs. seismicity, and QA blockers.
- Added cold-host offline `palikoi bundle verify` (`src/project/bundle_verify.rs`, MCP `verify_saved_bundle`, format `palikoi-bundle-verification/1`), upgraded `palikoi-paper` Round 3 multi-panel composite SVG/PNG synthesis, automatic **Cross-Disciplinary Consistency & Open Tensions** section/tables, and strict Round 3 unit/tension `verify-prose` checks, expanded Linux/macOS/Windows CI parity for `palikoi-paper`, and added standalone offline Round 1–3 verification to `tools/verify_research_release.py`.

- Added 3D implicit geological potential-field modeling (`src/implicit3d.rs`: `palikoi section implicit-3d` / `build_implicit_model_3d` Universal Hermite Cokriging with Matérn-5/2 covariance, borehole picks, linear/quadratic drift, explicit/estimated fault jumps, Marching Tetrahedra JSON/OBJ/glTF meshes, and `palikoi section slice` / `slice_implicit_model_3d` oblique 2D cross-section `interpreted_units` polygons), 3D geostatistics & Sequential Gaussian Simulation (`src/spatial_stats/krige3d.rs`: `palikoi spatial krige-3d` / `run_geostatistics_3d` directional variography, nested 3D anisotropy, block kriging, and seeded `P10`/`P50`/`P90`/exceedance SGS volumes), cross-platform HTML5 `<canvas>` offline workstation viewer (`src/export/viewer.rs`, `viewer.html`) with 3D mesh orbit, 3D volume slicing, rotatable stereonet, and embedded SVG SHA-256 verification, and full macOS VoiceOver accessibility labels across all native inspector panels (`src/native/`).
- Added 2D hydrogeology (`src/aqueous/flow2d.rs`: `palikoi aqueous flow-2d` / `simulate_groundwater_2d` heterogeneous steady/transient confined & unconfined Dupuit–Forchheimer solver with Dirichlet/Neumann/Cauchy BCs, rivers, wells, analytical Theis check within `< 1%`, RK2/RK4 capture-zone streamlines, and `flow2d_svg`), kinetic/high-ionic-strength reactive transport (`src/aqueous/kinetic_transport.rs`: `palikoi aqueous kinetic-transport` / `run_kinetic_reactive_transport` coupling TST mineral kinetics, Gaines–Thomas/Vanselow `Na–Ca–Mg` cation exchange, Davies/Extended Debye–Hückel/Pitzer comparisons with carbonate virial pairs in `src/aqueous/brine.rs`, and `transport_svg`), and pure-Rust paleomagnetism (`src/paleomag.rs`: `palikoi paleomag demag` / `analyze_paleomag_demag` Zijderveld + Kirschvink 1980 PCA, `palikoi paleomag directions` / `analyze_paleomag_directions` Fisher stats, McElhinny & Tauxe bootstrap fold tests, McFadden–McElhinny reversal tests, VGP/paleolatitude, and EarthByte 3.0 APWP overlays) wired across CLI, MCP, native `chart_view`, and `palikoi-paper`.
- Added seismic waveform ingestion (`tools/palikoi-ingest/src/seismic.rs`: MiniSEED SEED 2.4 including Steim-1/Steim-2, SAC auto-endianness with `-12345` sentinels, and SEG-Y rev 0/1 EBCDIC/IBM float) wired into `extract_external_data`, plus pure-Rust core seismology (`src/seismology.rs`: `palikoi seismology catalog` / `analyze_seismic_catalog`, `palikoi seismology moment-tensor` / `decompose_moment_tensor` with ISO/CLVD/DC & beachball SVG, and `palikoi seismology crustal` / `analyze_crustal_seismology` 1D rays, Wadati $V_p/V_s$, and Zhu–Kanamori $H$–$\kappa$ stacking).
- Added Tikhonov-regularized 2D geophysical & heterogeneous thermal inversion (`src/geophysics_inv.rs`: `palikoi section invert-potential` / `invert_potential_field` for gravity/magnetics with depth weighting, IRLS compactness, and L-curve selection; `palikoi section invert-thermal` / `invert_section_thermal` fitting unit conductivities $k_u$ and radiogenic heat productions $A_u$ with explicit Balfour fit/holdout IHFC cross-validation against the $19.7\ \mathrm{mW/m^2}$ uniform baseline) and geodesy workflows (`src/tectonics/geodesy.rs`: Delaunay/Shen `palikoi tectonics strain` and bounded Okada `palikoi tectonics invert-slip`), wired across CLI, MCP, native `chart_view`, and `palikoi-paper`.
- Added pure-Rust isotope geochemistry and cosmogenic exposure workflows (`src/isotopes.rs`, `src/isotopes/{stable,radiogenic,cosmogenic}.rs`): `palikoi isotopes stable` (`analyze_stable_isotopes`, VSMOW/VPDB conversions, cited fractionation library with explicit $T$ bounds, Rayleigh vs. closed distillation, Taylor 1977 water–rock exchange, and $\Delta_{47}$ clumped paleothermometry), `palikoi isotopes radiogenic` (`run_radiogenic_isotopes`, decay-corrected Sr–Nd–Pb ratios, $\varepsilon_{\mathrm{Nd}}(t)$, CHUR/$T_{\mathrm{DM}}$ model ages, Stacey–Kramers 1975 two-stage Pb evolution, binary mixing, and DePaolo isotopic AFC coupled to `magma.rs`), `palikoi isotopes isochron` (`run_york_isochron`, shared York 2004 correlated-error regression matching Table I Pearson controls to `< 1e-6`), and `palikoi isotopes cosmogenic` (`run_cosmogenic_exposure`, Stone 2000 production scaling, spallation/muon attenuation, $^{10}\mathrm{Be}$/$^{26}\mathrm{Al}$ exposure, steady erosion, and two-nuclide burial banana diagrams) with interactive native `chart_view` plots and `palikoi-paper` SVG/PNG figure export.
- Added pure-Rust structural geology workflows (`src/structural.rs`, `src/cross_section/restore.rs`): `palikoi structural fabric` (`analyze_structural_fabric`, Schmidt/Wulff lower and upper hemisphere stereonets, small circles, Bingham $\pi$/$\beta$ fold-axis eigenvectors, Vollmer $P/G/R$, Fisher mean/$\alpha_{95}$, Kamb contours, embedded `stereonet_svg`), `palikoi structural paleostress` (`invert_paleostress`, Angelier/Bott single- and multi-phase fault-slip stress-tensor inversion, 3D fault normal/shear stress and slip/dilation tendencies $T_s$/$T_d$ including mapped fault traces, `mohr_svg`), and `palikoi section restore` (`restore_cross_section`, bed-length & Epard–Groshong excess-area detachment balancing, impossibility flags, and `section assemble` integration).
- Added native macOS AppKit stereonet viewer (`src/native/structural_view.rs`) accessible from the command palette and saved `palikoi-structural-fabric/1` / `palikoi-paleostress/1` receipts, plus SVG/PDF/PNG figure export support in `palikoi-paper`.
- Added calibration attribution and redox-buffer workflows (`palikoi research calibrate`, `run_calibration_attribution`, `palikoi-calibration-attribution/1`, and optional `"attribution": true` / `lascar` mode in `research diagnose`) supporting `FMQ`, `NNO`, and `HM` oxygen fugacity buffers, Kress & Carmichael (1991) melt Fe³⁺/Fe_tot equilibrium, and formal residual decomposition for Acebuches (`SL-31` 950 °C melt deficit), Lascar/Holland (0.30 GPa `ds634` vs `ds634-hb-corrected` vs `tc_ds636`), and Whetstone Lake (`JFW-26` XRF vs MADE vs MnO/garnet-fractionation/ZnO).
- Added seeded multi-ellipsoidal + slice nested sampling (`palikoi uq nested`, `run_nested_sampling`, `palikoi-nested-sampling/1`) reporting marginal log-evidence (`log_z ± log_z_sigma`), information `H`, effective prior volume, and pairwise Bayes factors (`two_ln_b10`), verified within `< 0.10 nat` against analytical correlated multivariate Gaussian, bimodal mixture, and 2D eggbox quadrature benchmarks.
- Added coupled multi-physics Bayesian inversion (`palikoi uq joint`, `run_joint_inversion`, `palikoi-joint-inversion/1`) jointly constraining `burial_depth_km`, `basal_heat_flux_mw_m2`, `exhumation_rate_km_myr`, `radiogenic_heat_production_uw_m3`, and `retained_water_wt_percent` across equilibrium petrology, Dodson thermochronology cooling ages, and steady conductive heat flow / Bouguer gravity with split `R-hat`, `ESS`, `WAIC`, single-domain `ΔWAIC`, and nested `log_z`.
- Upgraded the Gibbs emulator to `palikoi-emulator-weights/2` (`src/emulator.rs`, `tools/prepare_emulator_sweep.py`, `tools/calibrate_georoc_emulator.py`) with multi-layer ReLU networks, hydrous (`H2O`) and redox (`Fe3+/Fe_tot`) sampling axes, dry-oxide specimen-disjoint leakage guards, full-covariance `precision_matrix` Mahalanobis scoring, and convex-hull separating halfspaces routing every out-of-domain query strictly to exact Gibbs while preserving `palikoi-emulator-weights/1`.
- Added a pure-Rust general CRS engine (`src/ingest/coords.rs`, `src/ingest/ntv2.rs`) supporting forward/inverse Lambert Conformal Conic (1SP/2SP), Albers Equal Area Conic, general Transverse Mercator, Polar Stereographic (Variants A/B), and Web Mercator on WGS84/GRS80/Airy 1830/Clarke 1866/custom ellipsoids, general 7-parameter Helmert datum shifts, SHA-256-pinned NTv2 `.gsb` grids, an embedded offline EPSG registry, and custom CRS definitions.
- Expanded `palikoi-ingest` with NetCDF-4/HDF5 variable and coordinate extraction (including Deflate/Shuffle/Fletcher32 filters, scale/offset, and NoData masks), Apache Parquet tabular extraction (`UNCOMPRESSED`/`SNAPPY`/`GZIP`, `PLAIN`/`RLE_DICTIONARY`, null bitmasks), multi-band and projected GeoTIFF coverage normalization with reprojection provenance, bounded read-only DuckDB/SQL snapshot parity (`palikoi-sql-select/1`), and cross-platform chunked/paginated HTTPS capture up to 256 MiB with strict secret scrubbing (`palikoi-ingest-response/2`).
- Wired `palikoi ingest extract`, upgraded `palikoi ingest fetch`, `extract_external_data` and digest-approved `fetch_remote_dataset` MCP tools, native macOS Import sheet previews for external formats, and Linux/macOS/Windows CI coverage for `palikoi-ingest`.
- Added SHA-256-pinned OSTN15 horizontal datum conversion, geographic GeoTIFF coverage import with floating-point atlas grids, and a read-only PostgreSQL/PostGIS extraction workflow.
- Added a macOS quality dashboard with linked sample selection, severity counts, findings, and all five QA/QC figures. The bivariate figure includes total-alkali versus silica and duplicate precision alongside Harker screening when available.
- Added mapped fault routing, registered section materials and gravity, held-out heat-flow checks, and pressure-dependent isograd projections. Scientific claims can report fixed-forward-model Bayes factors and paired Sobol robustness. The two capsule diagnoses can include independently regenerated water and redox contrasts.
- Added ICS 2026/06 and EarthByte geological history figures, jointly registered section overlays, multi-panel results, posterior plots, and manuscript ORCID and CRediT author metadata.
- Added interactive macOS scientific charts, source and mapping previews before pack creation, and nonblocking Study controls. The offline dossier now links the plots of an assembled section by distance.
- Added persistent provider profiles, live request previews, and separately approved sensitivity, hypothesis, Sobol, inversion, ingest and manuscript actions. Manuscript and advisory prose checks report mismatched evidence and preserve their audit records.

- Added push and pull-request checks across Linux, macOS and Windows. Added offline synthetic thermodynamic controls, native CLI and MCP replay tests, and checks for the independent Paper crate and Swift editor.
- Aligned Linux package names with the published archives, added lifecycle checks for published-version upgrades, and corrected Arch prerelease ordering.
- Split the native workspace controllers, shortened modal state borrows, fixed Intel macOS structure-return dispatch and surfaced Foundation transfer errors.
- Added per-command CLI help, order-independent options, JSON line and column errors, and exact large integer IDs.
- Added lazy atlas layers and a spatial index that preserves source feature order. MCP sessions refresh changed packs and expose resources and additional replay, terrain and validation tools.
- Added typed Study sensitivity and quantitative controls. New Study and Paper documents use Palikoi format names and accept previously published editions where they can be reopened.
- Added SHA-256-verified setup and preparation commands for local reference data. Bundled the CC BY 4.0 Wang capsule measurements and corrected the R2055 clinopyroxene P₂O₅ uncertainty against the authors’ Table 4.
- Added an offline replay path for custom amphibolite grids prepared with a pinned MAGEMin sampler. Independent field and experimental calibration targets remain tracked in the roadmap.
- Restored complete JSON in MCP text responses, advertised structured output schemas on supported MCP versions and made running sessions recheck pinned rotation poles and routes when either file changes.
- Accepted both workbook extract editions in the IHFC preparation tool. Added Paper formatting and regression checks and CLI/MCP parity for project migration, study analyses and atlas sections.
- Split native atlas rendering and Study panes into focused modules. Moved asynchronous requests and accessibility state under the native app.
- Allowed custom amphibolite preparation grids to specify their own pressure and temperature axes. Documented the retained legacy exchange identifiers for 1.0.
- Added opt-in coupled reaction and extraction enthalpy, prograde garnet-core isolation and energy residuals in JSON, linked transect views, Study receipts, manuscript exports and CSV.
- Added deterministic adaptive P–T diagrams via CLI, MCP and the native diagram window.
- Added weighted geochronology, age distributions, U–Pb concordia, Lu–Hf calculations and pinned Study analyses.
- Added seeded Sobol sensitivity, ensemble inversion and forward derivatives. Added Dodson screening, radial diffusion, coupled cooling ages and pinned EarthByte kinematics.
- Shared the live Gibbs engine across chemical bases. Added EPMA formulae, olivine thermometry, AFC, melt viscosity and decompression gas balances.
- Added charge-balanced aqueous water and brine calculations, one-dimensional reactive transport, basin backstripping, Bayesian age–depth inference and PBDB paleobiogeography.
- Added earthquake catalog summaries, fault stress, lithospheric yield strength, drainage, flexure, crater-count ages, powder reflections and spectral unmixing.
- Added digest-approved competing-hypothesis studies and manuscript evidence export. Added offline emulator preparation, held-out coverage checks and exact-solver fallback.
- Connected saved coupled projects to multivariate Sobol analysis, Bayesian hypothesis comparison, diffusion cooling ages and pinned plate kinematics. Added garnet Fe–Mg geospeedometry and Bayesian diagnostics in Word and PDF evidence exports.
- Added locally reproducible Green and Holland live Gibbs libraries, hydrous-phase eligibility, clinopyroxene and plagioclase exchange equilibria, garnet–biotite thermometry, GASP and published volatile-solubility calibrations.
- Added a fixed-concentration inlet ramp and refined advection option for reactive transport, an independent PHREEQC redox control, regional IHFC thermal inputs, whole-collection fossil resampling and native basin charts.
- Added pinned fault traces and elevation windows, Okada displacements and Coulomb stress, a built-in Mars chronology, general neutral-atom scattering factors and modified Gaussian spectral fitting.
- Recorded a specimen-disjoint GEOROC benchmark for the optional emulator. The recalibrated nominal 90% intervals covered 43 of 44 held-out specimens. All eight additional out-of-domain cases used exact Gibbs.
- Added a separately pinned Holland calibration with the upstream Ti-tschermakite activity correction. Recorded the four wet controls, the residual phase-mode discrepancy, and the Apollo 15 comparison of two published chronologies.
- Verified CLI and MCP parity across the new research domains, including both live Gibbs chemical bases and exact emulator fallback. Added the bundled neutral-atom XRD coefficients to the release data inventory.
- Added replayable table mappings with original bytes, units, uncertainty and detection-limit status. Added geographic and LAS atlas imports, coordinate conversion and explicit HTTPS response archives on macOS.
- Added CLI and MCP quality screening for geochemistry, provenance, spatial integrity and stratigraphy, with five diagnostic SVGs and reusable Aitchison transforms and PCA.
- Added geographic WFS GML and ERDDAP JSON ingestion with captured HTTP metadata. Added the optional read-only file extractor for SQLite, GeoPackage, Excel, Shapefile and classic NetCDF.
- Added per-assay chemistry findings to Study observation edition 2. Both previous observation editions can still be replayed.
- Added terrane-block kriging, mapped fault crossings, two-dimensional gravity and heat flow, a claim audit, and CLI and MCP diagnoses for the four pinned field and capsule controls.
- Added manuscript export for scientific receipts and QA reports, five citation styles, interchange bibliographies, and local geological maps. Figures export to SVG, vector PDF and 300 DPI PNG.
- Added the native command palette and a standalone browser viewer with a source digest check.
- Added research assistant request previews, HTTPS compatibility profiles, digest-approved sending, prose checks and typed sensitivity suggestions. Added MCP prompts, resource templates and progress across the three supported protocol editions.

## 0.9.0-alpha.8 · 2026-12-02

- Aligned the native desktop, packaged CLI/MCP, reference inventory and manuscript workflow under Palikoi.
- Adopted the Palikoi macOS bundle identifiers. Existing panel preferences, atlas settings, aliases and scientific formats remain supported.
- Added a public Apple Silicon testing preview. Optional reference inputs remain separately supplied and are authenticated by SHA-256.
- Added Linux package verification against the previous published version on both supported architectures.

### 2026-12-02 · Study workspace preview

- Added a native map-led Study workspace with a collapsible layer catalog, per-record evidence, model and assistant views, and linked burial and measured heat-flow sections.
- Added typed study reads, retained-water previews and approved replay through the CLI and MCP. Study observations and sensitivity receipts preserve evidence and content pins. The West Buchan sillimanite discrepancy remains visible.
- Added loopback-only advisory study questions through the optional manuscript companion. The result can propose a water value for a new preview.
- Added reproducible GFZ IHFC pilot preparation and the West Buchan, Dorset and Balfour study replay suite.
- Added clean-tag packaging tools and first-launch documentation for Windows and Linux CLI/MCP downloads.

## 0.9.0-alpha.7 · 2026-12-02

- Renamed the geoscience workbench Palikoi. Project and pack formats, MCP tool names and macOS bundle identifiers remain compatible.
- Introduced Windows ZIPs, Linux archives, Ubuntu Debian packages and Fedora RPMs for x64 and ARM64.

## Other changes included in the 0.9.0 preview series

- Adopted Apache 2.0 for Palikoi software and documentation. The macOS bundle carries the license, notices, data inventory and pinned CraftLibs attributions when the companion is included.
- Added offline worksheet-row extraction through the optional CraftLibs companion, with workbook hashes, original cell references, stored values and separate formulas.
- Updated the app guide, CLI help and README to describe the broader geoscience workbench.

- Added selectable Macrostrat strata and survey metadata, PBDB fossil collections, BGS borehole sections and regional engineering geology, USGS fault traces, and BGS rock specimens. Imported layers preserve the original publisher response and digest.
- Added Macrostrat and Australian ASTER map displays, BGS plane- and cross-polarized Kinnairdy previews, and offline imports for the two pinned GEOROC Anatolia–Iran Belt files.
- Added MCP lookup by source feature ID and network-denied replay checks for the Grand Canyon, Dorset, Westminster, San Andreas and Kinnairdy controls.

- Added `palikoi project export-transect` to replay a coupled project and export its georeferenced trajectory, phase codes and extraction totals as CSV.
- Added per-step phase and component CSV tables with a shared step index, solver status and explicit pre- and post-extraction units.
- New `palikoi-project/2` saves pin each referenced manifest and layer file by SHA-256. `project open` still accepts `palikoi-project/1`, and `project migrate` verifies a saved project before writing a content-pinned copy.
- Replay diagnostics identify the missing pack, changed pack material, differing source record, model or algorithm version, or specific calculated field.
- An empty `PALIKOI_ATLAS_PACKS` override selects no packs, so replay can identify the specific pack it requires.
- Added the **Data sources** catalog and local atlas-pack picker, including a reproducible 1:500,000 swisstopo country pack with source geology and tectonic lines.
- Added the ICS 2026/06 Earth timescale to the plate timeline and the linked native Whetstone views. A shared selection updates pressure–temperature, phase weights and fluid and melt inventories. It follows the measured assay to the map and resumes the selected model step.
- Added native terrain sections and coordinate–distance CSV export with grid cell indices, source datum and distinct missing and outside-grid statuses.
- Added offline subsurface sections for three IODP Expedition 313 boreholes. The native view, CLI and MCP retain 612 core runs, 87 interpreted boundary records, depth references, citations and source digests.
- Added a native manuscript editor with reorderable sections, linked figures and tables, custom equations and attachments. The optional CraftLibs companion exports editable Word and PDF with Cite Them Right Harvard citations, a LaTeX copy, evidence and pressure–temperature playback. The paper can gather observations from locally installed packs within an adjustable radius. An opt-in local model can draft additional prose for author review.
- Added the dedication in the Guide and a matching layered planetary mark for the app and macOS icon.
- Strengthened atomic project and export writes with a best-effort directory flush after publication and a macOS file-flush fallback on filesystems that lack full sync.
- Added an optional North Lake Van geology source with 45 corrected K–Ar ages. Selecting a dated specimen shows its 2σ range over the official ICS epochs and ages.
- Added Earth imagery that sharpens as the view zooms, with Sentinel-2 satellite data and finer swisstopo and USGS aerial layers where available. Close offline views use a local coordinate grid and installed layers.
- Added body-specific planetary imagery from NASA Trek, the Murray Lab CTX service and Lunaserv. The atlas switches to lunar NAC imagery at Apollo 15 and 17 and to the controlled HiRISE orthomosaic at Jezero within the covered areas.
- Added the USGS 1:75,000 Jezero and Nili Planum geology pack with independently selectable units, contacts, linear features and surface features, and the authors' registration limits.
- Added publisher catalogs for geological surveys, research archives and planetary missions. Imported dated sample tables keep row citations and source metadata while displaying ages in Ma and elevations in metres. Users can select the field separator and decimal convention.
- Added direct NASA PDS collection and product metadata, and Geoscience Australia interpreted ages, Lu–Hf specimen summaries and Lu–Hf analytical spots. Browse individual publisher records, save the original JSON, and save Australian selections as offline atlas layers.
- Added six national and one pan-European geology catalogs. Dated table imports also accept Arabic-Indic, Persian, Devanagari and fullwidth digits, Indian digit grouping and apostrophe grouping.
- Added the frozen 500-researcher screen across six Earth and planetary subfields, with 1,087 papers and 155 exact DataCite dataset links. Researchers, papers and dataset metadata are individually searchable. The 18 Keskin Erzurum–Kars ages retain original locality descriptions, units, uncertainties and Earth age context.
- Added HiRISE detail at Curiosity’s Gale Crater site from NASA Mars Trek through the publisher’s finest advertised tile matrix.
- Prepared the version 1.1.0 zircon-age pack with 21,789 measurements across 16 cited studies, using Wu, Fang and Ji v2.1. Added the CC BY 3.0 Toluca whole-rock assay table and verified conservative bulk mixing in the app, CLI and MCP.
- Added the independent 16LZWX2 amphibolite capsule benchmark with observed phase modes, analytical uncertainty and probe chemistry. The native comparison plots measured and predicted melt and the verification records held-out errors and sensitivity above the original calibration pressure.
- Added the Buchan source preset with 91 monazite analyses across three isotope-system layers, seven whole-rock assays, source grain identifiers and published uncertainty. The native picker pages through all matching records in the active layers.
- Added the offline Kinnairdy–Maunderlea transect with BGS bedrock and sample data pinned, and verified phase agreement and temperature, water, oxidation and drainage sensitivity.
- Added an optional EarthByte 3.0 reconstruction pack with 411 whole-Ma plate topology frames, selectable boundary categories and ICS age controls. The native, CLI and MCP outputs retain source identity, plate IDs, reference frame and SHA-256 pins.
- Added fractional-age point reconstruction with an explicit plate ID, finite-pole brackets and the selected moving-to-fixed rotation chain. Compared 42,340 positions and all 411 topology frames against PyGPlates 1.0.0.
- Made date-table pack export available on headless hosts by sharing the manifest JSON writer.
- Versioned portable metapelite Gibbs minimization and thermal arithmetic. Replay uses the recorded model for archived projects. `project upgrade-model` verifies the original and writes a new pinned project with a digest and numerical comparison.
- Added the offline research verifier for published project editions, plate model pins, four terrain profiles, dated age imports, laboratory and Buchan controls, and all three MCP protocol versions.
- Recorded bundled data citations, source terms and SHA-256 identifiers in a versioned release manifest. The candidate verifier locates the full pinned scientific input files in the macOS binary and checks the inventory copied into the signed bundle.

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
