# Compositional methods

`palikoi compositional analyze INPUT.json` evaluates `compositional-aitchison/v1`. The receipt pins the request and reports all part coordinates in the declared order. Explicit transforms require finite positive parts. Use the data-quality workflow to review censored and missing observations beforehand.

```json
{
  "operation": "transforms",
  "parts": [60, 33, 7],
  "other": [52, 37, 11],
  "power": 0.5,
  "partition": [
    {"positive": [1], "negative": [2]},
    {"positive": [1, 2], "negative": [3]}
  ]
}
```

Closure scales positive parts to sum to one. Perturbation closes the component-wise product and powering closes the component-wise power. The CLR coordinates subtract their log mean and the ALR coordinates subtract the log of the one-based reference part. The ILR transform uses the orthonormal sequential balances by default. You can supply an explicit partition with one-based part indices. The implementation checks orthonormality. Aitchison distance is Euclidean distance in CLR or ILR coordinates.

Use `operation: "pca"` and an array of `samples` with identical part order to calculate ordinary covariance PCA in CLR space. Outputs include eigenvalues, feature loadings by column and scores. Preserve the part labels with your inputs. The corresponding MCP tool is `analyze_compositional_data`. [Data quality and outlier screening](Data-Quality.md)

`regression` fits one linear response per ILR balance using the aligned `predictors` rows and an intercept. Coefficients retain the supplied predictor order and input scales. `discriminate` takes source `labels` for the training samples and a batch of `queries`. It reports nearest-centroid assignments by Aitchison distance and leave-one-out accuracy for groups with enough training records.

## Barrier kriging

`palikoi spatial krige INPUT.json` predicts a measured quantity within independent terranes. Supply `observations` with value, units, and optional measurement standard deviation, plus `queries` on the same coordinates. Use projected `x_m` and `y_m`, or decimal degrees with a shared geographic `origin` for the regional local plane.

Separate terranes through explicit labels, domain-spanning straight barriers or a digest-pinned installed polygon layer. The covariance matrix has independent blocks. The solver estimates an ordinary kriging mean and variance within each observed block. Queries in unobserved regions return an explicit status. Anisotropy uses a clockwise azimuth from north and a major-to-minor range ratio. Fit spherical, exponential and Matérn 3/2 covariance by weighted least squares on within-terrane variogram bins, or supply explicit parameters. The report includes leave-one-out errors, R² and empirical 95% coverage conditional on the chosen variogram. A two-terrane step control tests both sides to 10⁻¹².

For curved or multipart faults, supply `fault_layers` with `pack`, `version`, `layer`, `manifest_sha256` and `layer_sha256`, plus a `routing_grid` with `minimum_x_m`, `minimum_y_m`, `maximum_x_m`, `maximum_y_m`, `columns` and `rows` in the local geographic plane. An eight-neighbor lattice omits edges that intersect mapped traces. Each station attaches to visible corners of its cell. A normalized set of kernels centered on graph anchors provides a positive-semidefinite covariance by taking their dot product. A fault crossing the whole grid disconnects the blocks. Finite faults can transmit correlation along longer paths around their tips. Reported variogram bins use within-block pairs with direct visibility. Refine the grid around narrow gaps and confirm the result is stable at the chosen resolution.

## Geological transects and physics

`palikoi section build INPUT.json` combines a selected native elevation grid, sampled survey units and projected boreholes along a great-circle section. Survey contacts are brackets between sample positions. Give `fault_layers` to intersect the section with installed traces and preserve the matching feature IDs and layer pins. Explicit structural projections retain their apparent dip, throw and source. The section preserves the native elevation datum, missing grid coverage and distinct borehole depth references. [Atlas packs and borehole sections](Atlas-Packs.md)

`palikoi section gravity INPUT.json` integrates the vertical gravity from closed simple density polygons with infinite strike. Use metre coordinates, positive-downward depth and kg/m³ density contrast. The output gives downward-positive gravity in mGal and residuals when stations provide independent observations. Analytical cylinder and wide-slab controls agree to 10⁻⁶ mGal. [Talwani, Worzel and Landisman (1959)](https://doi.org/10.1029/JZ064i001p00049)

`palikoi section thermal INPUT.json` solves a rectangular steady conductive grid with harmonic conductivity at cell faces, fixed surface and basal temperatures, and fixed or insulating sides. Provide conductivity in W/(m·K) and heat production in W/m³. The solver reports its convergence tolerance, upward heat flow at the first grid face and linearly interpolated isotherm crossings. A layered control uses the analytical thermal resistance at each interface. A two-dimensional sinusoidal boundary benchmark verifies second-order refinement.

An optional `heat_flow_calibration` block takes a replayable IHFC Study `observations` report, explicit `stations` with `record_id`, one-based model `column` and `registration_source`, plus `minimum_offset_c` and `maximum_offset_c`. A second solve measures the linear first-face flux response to a 1 °C shift in basal temperature. Bounded least squares fits one uniform basal shift. The receipt reports the original and fitted flux at every registered station and records whether the fit reached a bound. Use independent data to verify a calibrated section and keep the station-to-column assignment explicit. [IHFC workflow](Study-Workspace.md#dorset-and-balfour)

Add `interpreted_units` to the section build request. Each polygon needs an `id`, `lithology`, `source` and `vertices` in metres along section and positive down from the native vertical datum. `section gravity` can use this receipt through `section` and `section_density_contrasts`. `section thermal` accepts it through `section_materials` with `grid_top_depth_m` and sourced conductivity and heat production `assignments`. The regular thermal grid retains the explicitly supplied background outside interpreted units. Both physical receipts retain the same section digest. A heat-flow `station` with `role: "holdout"` is excluded from fitting and reported in a separate RMSE. At Balfour, the uniform demonstration fits 36.3 mW/m² at the calibrated station and misses the 56.0 mW/m² held-out observation by 19.7 mW/m².

An `isograds` entry declares a reaction, source, reference temperature and pressure, slope in °C/GPa, assumed overburden density and calibrated pressure and temperature bounds. An optional `unit_id` confines reported crossings to a registered unit. Each predicted crossing gives distance, depth relative to the grid top and native section datum, pressure and temperature. The pressure conversion uses constant density and standard gravity from the model top. Observed mineral assemblages and fluid activities remain independent constraints on the interpretation.

`palikoi section restore` and `palikoi structural fabric` / `paleostress` extend section assembly with balanced bed-length and Epard–Groshong detachment checks, Schmidt/Wulff stereonets, Bingham/Vollmer/Fisher/Kamb statistics, and 3D slip/dilation tendencies. [Structural geology](Structural-Geology.md)

`palikoi isotopes stable`, `radiogenic`, `isochron`, and `cosmogenic` add VSMOW/VPDB conversions, Rayleigh/Taylor water–rock exchange, $\Delta_{47}$ clumped thermometry, Sr–Nd–Pb/AFC/Stacey–Kramers evolution, York (2004) correlated-error isochrons, and Stone (2000) $^{10}\mathrm{Be}$/$^{26}\mathrm{Al}$ exposure–burial banana diagrams. [Isotope geochemistry](Isotope-Geochemistry.md)

`palikoi section invert-potential`, `palikoi section invert-thermal`, `palikoi seismology`, and `palikoi tectonics strain` / `invert-slip` add Li–Oldenburg 2D gravity/magnetic inversion, unit-constrained heterogeneous thermal $k$/$A$ cross-validation (evaluating Balfour held-out heat flow against the 19.7 mW/m² uniform baseline), moment-tensor/crustal seismology, and GNSS strain / Okada slip inversion. [Seismology and inversion](Seismology-and-Inversion.md)

`palikoi aqueous flow-2d`, `palikoi aqueous kinetic-transport`, `palikoi paleomag demag`, and `palikoi paleomag directions` add heterogeneous 2D confined/unconfined groundwater flow with RK2/RK4 streamlines and analytical Theis verification, multi-species TST mineral kinetics & Gaines–Thomas/Vanselow cation exchange, Kirschvink (1980) PCA demagnetization, and Tauxe bootstrap fold tests, McFadden–McElhinny reversal tests, and EarthByte 3.0 APWP paleolatitude overlays. [Hydrogeology and paleomagnetism](Hydrogeology-and-Paleomagnetism.md)

`palikoi section implicit-3d`, `palikoi section slice`, and `palikoi spatial krige-3d` add 3D Hermite cokriging potential-field modeling with fault discontinuities, Marching Tetrahedra JSON/OBJ/glTF meshes, oblique 2D cross-section polygons (`interpreted_units`), 3D anisotropic variography/block kriging, and deterministic seeded Sequential Gaussian Simulation, paired with an interactive HTML5 workstation viewer (`export-viewer`) and native macOS VoiceOver accessibility audit coverage. [3D implicit modeling and geostatistics](Implicit-3D-and-Geostatistics.md)

`palikoi research audit-consistency` and `palikoi bundle verify` audit cross-disciplinary physical agreements/tensions across all models (`palikoi-consistency-audit/1`) and perform cold-host offline SHA-256 + deterministic replay verification (`palikoi-bundle-verification/1`). [Consistency audit and release verification](Consistency-Audit-and-Release.md)

## Scientific claim audit

`palikoi study claim-audit INPUT.json` replays an approved comparison between distinct null and alternative hypotheses. A request states the quantitative claim, the minimum standardized squared-error reduction, the maximum standardized residual and the required number of independent evidence streams. Every reserved observation belongs to exactly one declared stream.

The report records within-scope held-out error, available ΔWAIC, missing predictions and every disconfirming record. The analytical robustness calculation evaluates exact extrema across independent ±1σ intervals on the observed values. An optional verified Sobol receipt provides a separate parameter-sensitivity record. The declared evidence sources and the full comparison remain inspectable by their digests. Classification is governed by the specified criterion and comparison scope. [Competing hypotheses](Study-Workspace.md#competing-hypotheses)

Set `bayes_factor.likelihood` to `independent-reported-gaussian` with an assumption source to calculate the log Bayes factor for fixed null and alternative predictions on all matched numerical holdouts. This likelihood uses point priors on the declared forward predictions and the reported Gaussian measurement errors. It complements ΔWAIC from sampled inversions. Use `parameter_robustness` with a `seed`, a power-of-two sample count from 8 to 128, and sourced `parameters` entries with `key`, `minimum` and `maximum`. Each paired Sobol point reruns the two hypotheses and evaluates the same reserved data. The receipt preserves sampled threshold excesses and disconfirming predictions.

## Diagnose reference residuals

Use `palikoi research diagnose INPUT.json` or the MCP tool `diagnose_reference_residuals`. Set `case` to `whetstone`, `acebuches`, `16lzwx2` or `west-buchan`. Install the matching reference grid or field packs. For field comparisons an optional `project` can supply a replayable archived coupled project for the same bound specimen.

The capsule comparisons keep melt and mineral modes on their published weight or volume bases and retain the grid's phase-boundary records. Add `"capsule_contrasts": true` to compare an independent direct-MAGEMin baseline with separate water and ferric-fraction perturbations at every capsule P–T. The archived calculation includes the assay hash, inputs, calibration revision, library hashes, and residuals on the original measurement basis. The prepared controls reproduce twice byte for byte with `tools/prepare_capsule_contrasts.py`. The initial capsule water and ferric fractions remain scenario assumptions.

The field controls compare the saved baseline with one-at-a-time retained-water and redox sensitivities, then compare 0% and 50% garnet isolation under identical v3 heat settings. Whetstone uses 2 and 6 g retained water per 100 g modeled dry oxides. West Buchan uses 0.75 and 4 g controls. Both vary modeled initial ferric fraction by ±0.05 within 0–1. Analytical uncertainties are explicit in the report. [Whetstone field modes](Whetstone-Lake.md) · [West Buchan](Buchan-Transect.md) · [Capsule controls](Metabasite.md)

## Calibration attribution and redox buffers

Use `palikoi research calibrate INPUT.json` (`run_calibration_attribution`, format `palikoi-calibration-attribution/1`) or `"attribution": true` on `research diagnose` to separate water-budget, redox-buffer (`FMQ`, `NNO`, `HM`, plus Kress & Carmichael 1991 melt $\mathrm{Fe}^{3+}/\mathrm{Fe}_{\mathrm{tot}}$), bulk-domain (`XRF` vs `MADE`), garnet fractionation, and minor-oxide (`MnO` / `ZnO`) terms without modifying archived v1/v2 or `ds62`/`ds634` replay contracts:

- `acebuches` decomposes the 17.90 vol% SL-31 melt deficit (32.0 vol% observed vs 14.10 vol% baseline) across amphibole structural water (`0.65 -> 0.98 g/100g` dry) and reduced capsule $\mathrm{Fe}^{3+}/\mathrm{Fe}_{\mathrm{tot}}$ (`0.10 -> 0.05`), preserving the remaining melt-activity residual explicitly.
- `lascar` evaluates `FMQ`, `NNO`, `HM`, and experimental $\Delta\mathrm{FMQ}$ (`+3.48` to `+3.56`) paths at 0.30 GPa (`Stechern et al. 2024`), comparing dissolved $\mathrm{H}_2\mathrm{O}$ solubility against measured glass (`6.92–7.61 wt%`) and comparing `holland-2018-ds634-hb-corrected` (`94.33–96.85 wt% liq`, `0–0.65 wt% hb`) against `tc_ds636` at QFM+3.56 (`84.97 wt% liq`, `3.89 wt% hb`) and the 1060 °C control (`87.42` vs `77.26 wt%` liquid).
- `whetstone` evaluates live `metapelite-gibbs-minimization/v2` and archived `v1` across `XRF`, `MADE`, `MnO`-free `MnNCKFMASHT`, 3 wt% EPMA garnet-core subtraction, water (`2–6 g`), and ferric (`0.05–0.20`) perturbations on G2 (`JFW-26`), tracking the shift toward measured `26.20 ± 3 vol%` staurolite alongside unmodeled `ZnO` and remaining ilmenite/rutile mismatch.
- `redox-equilibrium` evaluates Kress & Carmichael (1991) $\mathrm{Fe}^{3+}/\mathrm{Fe}_{\mathrm{tot}}$ and $\log_{10} f_{\mathrm{O}_2}$ for user-supplied melt oxides, $P$, $T$, and `FMQ`/`NNO`/`HM` buffer offsets.

## Ellipsoidal nested sampling and Bayes factors

Use `palikoi uq nested SETUP.json [RESULT.json]` (`run_nested_sampling`, `palikoi-nested-sampling/1`) to compute exact marginal log-evidence (`log_z ± log_z_sigma`), Skilling information `H`, effective prior volume (`exp(-H)`), and pairwise model Bayes factors (`two_ln_b10`, Kass–Raftery scale) using `SplitMix64` seeded multi-ellipsoidal bounding with recursive 2-means splits, overlap accounting, and coordinate-slice sampling fallback.

- Built-in analytical controls include correlated `multivariate-gaussian`, `bimodal-gaussian`, and 2D `eggbox` benchmarks alongside arbitrary offline `Forward` models (`weighted-sum`, `calcite`, `thermal`, `coupled-transect`).

## Joint multi-physics inversion

Use `palikoi uq joint SETUP.json [RESULT.json]` (`run_joint_inversion`, `palikoi-joint-inversion/1`) to couple equilibrium petrology (`peak-pressure-gpa`, `peak-temperature-c`, `melt-fraction`, `hydrous-mode-vol-percent`, or live `metapelite-phase-mode`), Dodson thermochronology cooling ages (`crate::diffusion::dodson_closure_c`), and steady conductive crustal geotherm / surface heat flow / Bouguer gravity (`surface-heat-flow-mw-m2`, `bouguer-gravity-mgal`) on up to five shared lithospheric parameters (`burial_depth_km`, `basal_heat_flux_mw_m2`, `exhumation_rate_km_myr`, `radiogenic_heat_production_uw_m3`, `retained_water_wt_percent`). Both ensemble MCMC (`split_r_hat`, `autocorrelation_ess`, `WAIC`, single-domain `delta_waic_subset_minus_joint`) and nested-sampling `log_z` are reported on every run.
