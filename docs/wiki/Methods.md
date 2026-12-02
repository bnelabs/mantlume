# Scientific methods and validation

## Buffered calcite at 25 °C

`calcite-buffered-25c/v1` resolves seven aqueous species from fixed pH, prescribed ionic strength and the total dissolved calcium and inorganic carbon. Inputs are mol/kg water. The pH is `−log₁₀(a_H⁺)`. The Davies correction uses `A = 0.509`, neutral species use unit activity coefficients, and the model takes water activity as one.

The solver uses bicarbonate as an independent unknown. Carbonate, dissolved CO₂, and the calcium complexes follow from mass action. Substitution of the calcium balance leaves one monotonic carbon-balance residual, solved by a bracketed bisection. Boundaries enforce the finite inventory. The modeled calcium complexes are aqueous CaCO₃, CaHCO₃⁺ and CaOH⁺.

| Reaction orientation | Tabulated log₁₀ K |
| --- | ---: |
| CO₃²⁻ + H⁺ → HCO₃⁻ | 10.329 |
| CO₃²⁻ + 2 H⁺ → CO₂ + H₂O | 16.681 |
| Ca²⁺ + CO₃²⁻ → CaCO₃(aq) | 3.224 |
| Ca²⁺ + CO₃²⁻ + H⁺ → CaHCO₃⁺ | 6.270 |
| Ca²⁺ + H₂O → CaOH⁺ + H⁺ | −12.78 |
| Calcite → Ca²⁺ + CO₃²⁻ | −8.450 |

The table uses selected constants from the USGS `phreeqc.dat` database as recorded in the pinned revision. The reduced species list and fixed activity model make this a separately defined calculation. [USGS PHREEQC manual](https://doi.org/10.3133/tm6A43) · [Pinned database](https://github.com/usgs-coupled/phreeqc3/blob/5cf6b6e0af74807dc08df6d113388ba5bc40cf83/database/phreeqc.dat)

Calcite saturation is `Ω = a_Ca²⁺ × a_CO₃²⁻ / K_sp` and the saturation index is `log₁₀ Ω`. The rate is `dξ/dt = k × A × (1 − Ω)`, where ξ is net dissolution in mol/kg water, `k` is in mol/m²/s, and `A` is reactive surface area in m²/kg water. Each dissolved mole adds one mole to both the calcium and inorganic carbon pools. Precipitation consumes both. Reactive area is prescribed over the whole run. The rate constant supplies a kinetic scenario and needs independent calibration for a material and experiment.

Integration uses implicit Euler with step doubling, monotone bounded root solves and a local extent tolerance of `1e−10 + 5e−5 × |ξ|` mol/kg water, using the larger magnitude across the compared steps. It stops movement at the feasible equilibrium or inventory limit. Output samples are evenly spaced in elapsed time, and adaptive internal steps may be finer. Default inputs use a synthetic reference water.

### Domain

The accepted inputs include pH 4–10, ionic strength 0–0.1 mol/kg water, and individual total inventories subject to a 0.05 mol/kg water calcium and inorganic-carbon limit. This is a buffered scenario for controlled sensitivity studies. Closed-CO₂ or gas-exchange calculations, charge and redox balance, transport, salinity treatment with Pitzer or SIT, precipitation nucleation and geological pressure–temperature paths require additional models.

### Numerical checks

The tests verify aqueous calcium and carbon closure to `2 × 10⁻¹³` mol/kg for the reference run, solid supply limits, the zero-rate limit, precipitation from a supersaturated initial state, and sampling sensitivity. A separate benchmark solves a quadratic for **free carbonate**, then integrates the reference case with explicit fourth-order Runge–Kutta at five-second intervals. Repeating with ten-second intervals gives consistent results.

| Independent benchmark, 24 h reference | Value |
| --- | ---: |
| Initial calcite SI | −0.742240919865 |
| Final dissolved calcite extent, mol/kg water | 0.000890526677752 |
| Final SI | −0.028638034149 |

With 121 output samples, the calculated final extent differs by about `6.34 × 10⁻⁷` mol/kg water and the SI differs by about 0.00034. The release tests compare the implemented SI and extent with that benchmark. This checks numerical implementation for the specified equations. A calibrated experimental benchmark remains a roadmap gate. [Roadmap](https://github.com/bnelabs/telludeck/blob/main/ROADMAP.md)

## Temperature and shallow displacement experiments

`calcite-buffered-thermal/v1` uses the same bracketed aqueous mass balances and adaptive kinetic integrator. The thermal model evaluates the PHREEQC 3.8.6 analytical log-K expressions for bicarbonate, dissolved CO₂, aqueous calcium carbonate, calcium bicarbonate and calcite. Calcium hydroxide retains its tabulated expression. The temperature-dependent Davies coefficient is normalized to 0.509 at 25 °C, using the Malmberg–Maryott water permittivity equation and interpolated freshwater densities. The kinetic coefficient and reactive area are explicit case inputs. [Pinned PHREEQC database](https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat) · [USGS analytical equation](https://water.usgs.gov/water-resources/software/PHREEQC/documentation/phreeqc3-html/phreeqc3-36.htm) · [NBS permittivity](https://doi.org/10.6028/jres.056.001)

A prescribed vertical displacement changes the parcel's depth relative to the supplied surface. A prescribed geothermal gradient converts final depth to an isothermal reaction temperature. The report includes the corresponding hydrostatic pressure estimate for fresh water and records the thermodynamic reference pressure separately. The scenario retains original atlas attributes and allows a version-pinned, metre-and-datum-checked elevation pixel to set the initial depth. [Run a terrain-linked experiment](Scenario-Experiments.md)

An independent quadratic for bicarbonate, followed by explicit fourth-order Runge–Kutta at two-second steps, matched the initial saturation index within `2 × 10⁻¹¹` and the final net extent within `1.3 × 10⁻⁷` mol/kg across the four cases in the two tutorials. The model also rejects mismatched terrain datums before running.

## Aqueous sulfate and mineral equilibrium

`aqueous-sulfate-equilibrium/v1` tracks dissolved calcium, barium, strontium and sulfate with three neutral sulfate pairs, HSO₄⁻ and CaHSO₄⁺. The solver uses prescribed pH, ionic strength, a Davies activity correction and unit water activity at a 1-atmosphere reference. Inputs use mol/kg water. Pairing constants use tabulated log K or the prescribed reaction enthalpy. Minerals use the source analytical log-K expressions. The gypsum expression uses the last entry in the pinned PHREEQC release. The anhydrite expression's source measurements are annotated 50–160 °C. TelluDeck evaluates that same analytic curve for cooler cases, which are an extrapolation. [Pinned phase and aqueous data](https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat)

For a given free sulfate molality, each metal is either exhausted in the dissolved pool or capped at the smallest solubility product among its permitted phases. A monotonic sulfate-balance root simultaneously accounts for aqueous species and solids. The least soluble permitted calcium sulfate hydrate is selected at the prescribed temperature and water activity. Where its solubility products coincide, the result flags an underdetermined gypsum–anhydrite split. Kinetics and mixed salts require additional models. [Inputs and cases](Scenario-Experiments.md)

## Igneous trace redistribution

`modal-trace-redistribution/v1` computes bulk `D = Σ wᵢ Dᵢ` from prescribed solid mass fractions and measured or supplied mineral/melt coefficients. Equilibrium batch melting gives `Cₘ = C₀ / [D + F(1 − D)]`. Aggregated fractional melting gives `Cₘ = (C₀ / F)[1 − (1 − F)^(1/D)]`. For Rayleigh crystallization, the remaining liquid has `Cₘ = C₀ F^(D − 1)`. The code computes both reservoir inventories and checks their sum against the initial concentration. When all selected minerals have a reported coefficient error for an element, it evaluates lower and upper melt estimates across that coefficient range. These bounds describe sensitivity to the supplied coefficient errors. The phase modes and melt fraction are user inputs and remain fixed in each case. [Apollo and laboratory input data](Scenario-Experiments.md)

## Plate trajectories and spatial interpretation

Without the optional model pack, the globe can show two control points queried from GPlates' `ZAHIROVIC2022` model, every 20 Ma from 0 through 120 Ma. Great-circle interpolation fills the intervals. The result shows illustrative point motion against a present-day background. [GPlates model inventory](https://gwsdoc.gplates.org/models/)

A 2026-12-02 comparison with the public GPlates service matched all 14 bundled published points. At intervening 10 Ma reference ages, the largest great-circle differences were about 157 km for the Cape Town track at 70 Ma and 121 km for the Sydney track at 10 Ma. The optional EarthByte 3.0 pack supplies versioned finite poles, topology with source IDs from present to 410 Ma, and a numerical comparison against PyGPlates. [GPlates point query](https://gwsdoc.gplates.org/reconstruction/reconstruct-points/) · [Offline plate reconstruction](Plate-Reconstruction.md)

## Formation-bound metamorphic path

`metamorphic-al2sio5-hp2011/v1` evaluates the stable pure andalusite, kyanite or sillimanite along an Earth crustal path. An exact atlas polygon with its unit code or the cached 1:50,000 BGS response identifies the study site. The measured phase volume percentage supplies a finite Al₂SiO₅ pool. A percent in one litre of reference rock corresponds to ten cubic centimetres. The model converts that volume to moles using the observed phase's reference molar volume at 298.15 K and 1 bar. The remaining rock serves as background. [Site, measurements and inputs](Scenario-Experiments.md#formation-bound-metamorphic-path)

Depth varies linearly between the prescribed waypoints. Lithostatic pressure is `P = P₀ + ρgz`, with constant column density, standard gravity and a 1-bar surface pressure. With thermal relaxation, the code integrates `dT/dt = [T_surface + gradient × z(t) − T]/τ` analytically on each segment. The finite response time lets a sample heat after burial stops or cool after exhumation. Prescribed knot temperatures can also be used and interpolated linearly. This parameterized model uses elapsed time from the start of the scenario. Depth and heating history are inputs.

At each evaluation the code integrates `Cₚ(T)` for the reference enthalpy and entropy and the modified Tait volume equation for the pressure term in `G(P,T)`. It minimizes the sillimanite ordering correction over the allowed site occupations. The pure phase with the lowest molar Gibbs energy receives the conserved inventory. At a numerical tie the returned bounds share a single coupled total. Relative Gibbs energies show the margin between candidates. The tie tolerance is numerical and supplies no scientific error bar. Switch intervals are bounded by evaluated frames. A short excursion can fall between successive output samples. [Holland and Powell 2011, original Tables 2a and 2c and equations 1–3 and 11–13](https://doi.org/10.1111/j.1525-1314.2010.00923.x) · [Sillimanite order-disorder formalism](https://doi.org/10.2138/am-1996-11-1214)

The calculation covers **0.1–1.2 GPa and 400–800 °C**. It assumes a closed, equilibrating Al₂SiO₅ pool with pure phases. Whole-rock phase appearance, rates, inherited minerals, fluids and melt require additional models. Glen Roy samples can preserve textures from multiple events and partial equilibration. [Petrographic observations](https://doi.org/10.1111/jmg.12467) · [Coupled modelling milestone](https://github.com/bnelabs/telludeck/issues/12)

Numerical quadrature of the heat capacity and pressure–volume terms, direct minimization of the ordering term, and fourth-order Runge–Kutta integration of the thermal history reproduce all 73 example frames. The calculated triple point is about 0.428 GPa and 534 °C, close to the published thermodynamic calculation of 0.43 GPa and 534 °C. The laboratory comparisons below show the model dependence of a boundary, especially at 600 °C. [HP2011 triple point](https://doi.org/10.1111/j.1525-1314.2010.00923.x) · [Bohlen, Montana and Kerrick experiments](https://pubs.usgs.gov/publication/70016652)

| Temperature | Calculated kyanite–sillimanite boundary | Published experimental bracket |
| ---: | ---: | ---: |
| 600 °C | 0.565 GPa | 0.60–0.65 GPa |
| 700 °C | 0.774 GPa | 0.70–0.80 GPa |
| 800 °C | 0.985 GPa | 0.95–1.00 GPa |

## Glen Roy whole-rock equilibria

The bulk comes from the Glen Roy Leven Schist XRF column in Lambert, Holland and Winchester, Table 1. It includes SiO₂, Al₂O₃, total Fe as Fe₂O₃, MgO, CaO, Na₂O, K₂O, TiO₂, MnO and P₂O₅. The calculation uses the article's **0.81 wt% TiO₂**. The BGS online transcription reads 8.81 wt%. Phosphate and trace elements are outside the modeled chemical system. They are excluded before normalization. [Original XRF table](https://citeseerx.ist.psu.edu/document?doi=1ae6dda352c4dbd4a593fd1c2cab698d4c2e8a48&repid=rep1&type=pdf#page=4) · [Survey memoir](https://webapps.bgs.ac.uk/memoirs/docs/B01905.html)

Total iron is converted to moles of Fe. The reference input uses FeO for that iron and an excess oxygen component `O` of half a mole per mole of prescribed ferric Fe. The example sets Fe³⁺/ΣFe to 0.10 and adds 3 g H₂O to the reported dry-oxide basis. The modeled system is closed after this preparation, with retained melt and fluid. A signed `O` contribution is permitted in phase compositions because `O` is a basis component. Total phase masses remain positive. Neither H₂O nor ferric fraction was reported in the original XRF assay.

MAGEMin 2.1.0 computes 12,231 equilibrium states by Gibbs energy minimization at 0.01 GPa and 2 °C spacing. The `mp` database uses Holland–Powell `tc_ds62` endmembers and metapelite activity–composition models calibrated with experimental and natural mineral data. The grid includes 21 modeled phase codes across its domain, including mineral solutions, aqueous fluid and silicate melt. The preparation script checks convergence and reconstructs the modeled bulk from the phase contributions before accepting each node. [MAGEMin method](https://doi.org/10.1029/2022GC010427) · [Endmember data](https://doi.org/10.1111/j.1525-1314.2010.00923.x) · [Metapelite solution models](https://doi.org/10.1111/jmg.12071) · [Mn extension](https://doi.org/10.1111/jmg.12095)

At runtime the Rust app evaluates the lithostatic and thermal path and reads the bundled grid. Where all contributing nodes agree on the phases present, it interpolates each phase's oxide mass contributions so that their sum conserves the modeled bulk. Where the neighboring assemblages differ, the result reports those separate candidates and their node amounts. A phase-boundary frame leaves the queried assemblage and amounts unresolved. This workflow varies pressure and temperature for the pinned bulk and water and redox assumptions. Another bulk requires a new reference calculation.

Direct MAGEMin runs at 73 default-path conditions matched all 59 resolved assemblages. The largest resolved phase-amount difference was 0.0036 weight percentage points. At 128 additional off-grid conditions, all 106 resolved assemblages matched, with a maximum difference of 0.088 weight percentage points. The direct equilibrium was among the reported candidates at all 36 flagged conditions across these checks. A second reference solver configuration returned the same phase sets at the four default waypoints. These are numerical checks for the selected thermodynamic calibration. The local UGR0 and UGR1 petrography records sillimanite with staurolite. The modeled heated waypoint instead has sillimanite and aqueous fluid, with staurolite absent. The measured chemistries and thin sections represent different sampling scales, and the study documents partial equilibration. [Field and thin-section evidence](https://doi.org/10.1111/jmg.12467)

To reproduce the grid in a preparation environment, make the official MAGEMin 2.1.0 library available through the Python `magemin` 0.1.3 wrapper and set its `MAGEMIN_LIB_PATH`. Then run `python tools/prepare_glen_roy_equilibria.py OUTPUT.mtp`. The companion manifest defines the inputs, axes and published table checksum. The app bundles only the numerical equilibrium data. [Reference release](https://github.com/ComputationalThermodynamics/MAGEMin/releases/tag/v2.1.0) · [Glen Roy source manifest](https://github.com/bnelabs/telludeck/blob/main/assets/glen-roy-whole-rock.json)

## User-supplied whole-rock equilibrium

`metapelite-gibbs-minimization/v1` calculates equilibria in the Mn–Na–Ca–K–Fe–Mg–Al–Si–H–Ti–O oxide system at **0.20–1.00 GPa and 420–720 °C**. It uses the supplied dry oxide values, explicitly retained H₂O, and bulk ferric Fe fraction. Total Fe is converted to moles and expressed as FeO plus 0.5 mol of excess oxygen per mol of ferric Fe. Once this dry basis is prepared, the prescribed water is added in grams per 100 g of modeled dry oxides. The normalized bulk conserves the 11 modeled components at every point. The initially specified ferric fraction sets a closed oxygen inventory. Mineral oxidation is determined by the allowed phases and their equilibrium compositions.

The calibration includes 15 mineral and melt solution models and 13 stoichiometric phases, including pure H₂O fluid. It uses the Holland–Powell `tc_ds62` standard states and metapelite activity–composition models from MAGEMin 2.1.0. The phase library contains composition and site-occupancy coefficients, configurational activities, and symmetric or van Laar interaction energies. Piecewise Chebyshev polynomials evaluate standard-state Gibbs energies at new conditions. In 937 additional pressure–temperature checks, the maximum difference from a source standard-state energy was 0.00236 kJ/mol. These coefficients represent properties of individual phases. The Rust solver evaluates and assembles phases for the current input at run time. [Holland–Powell dataset](https://doi.org/10.1111/j.1525-1314.2010.00923.x) · [Metapelite models and benchmarks](https://hpxeosandthermocalc.org/the-hpx-eos/the-hpx-eos-families/metapelite-set/) · [Mn-bearing extensions](https://doi.org/10.1111/jmg.12095) · [MAGEMin method](https://doi.org/10.1029/2022GC010427)

At each pressure and temperature, revised simplex minimizes Gibbs energy on nonnegative phase amounts subject to oxide conservation. Each column represents a fixed point in a solution phase's composition space. The solver starts at feasible vertices and mixtures, searches several solution compositions against the LP's chemical-potential plane, and adds favorable columns before solving again. It checks oxide closure and reports the most favorable additional column found in its final search. A frame marked `search-limit` reached the refinement cap with a remaining tested improvement above 0.003 kJ per kg of candidate phase. The recorded diagnostic describes the search performed. Degenerate equilibria, fine solvi and alternative local minima can require a more exhaustive calculation. [Pseudocompound method](https://doi.org/10.1016/j.epsl.2005.04.033)

Phase amounts are weight percent of the modeled wet bulk. The output groups nearby columns of the same solution model and includes oxide masses and signed endmember coordinates for each resulting population. Closely mixed hematite–ilmenite compositions are reported as the Fe–Ti solid solution. The standalone path orders independent equilibria with fluid and melt retained. The melt model is enabled from 500 °C. The coupled Whetstone Lake path uses the same phase library and equilibrates the remaining bulk after each extraction. [Coupled transect](Coupled-Transect.md)

`metapelite-gibbs-pressure-derivative/v1` estimates each active pseudocompound's molar volume from ∂G/∂P at fixed temperature and composition. The derivative includes the standard-state Chebyshev coefficients and the pressure-dependent excess energy. One kJ/GPa equals one cm³. Multiplying by formula moles and summing gives `volume_cm3_per_100g_bulk`. `solid_vol_percent` normalizes by the total volume of solids, excluding free H₂O and melt. If a solid has no positive finite volume, the frame leaves these normalized fractions empty. Direct finite differences agree with the analytic derivative for the quartz, biotite, garnet and feldspar controls at 0.75 GPa and 620 °C.

Validation compared 80 direct MAGEMin equilibria for the published Glen Roy mean and five published pelite medians, including worldwide, Dalradian, Moine, Himalayan and Sanbagawa compositions. It varied water from 0 to 4 g per 100 g dry and initially ferric iron from 0% to 45%. At a phase presence threshold of 0.10 wt%, 78 of 80 assemblages agreed when the Fe–Ti oxide compositions were grouped by solution family. The largest difference in a phase family amount was 0.354 weight percentage points. The two unmatched cases involved a small amount of paragonite-rich mica or magnetite-rich spinel. These comparisons check numerical agreement for the selected calibration. [Published assay compilation](https://doi.org/10.1130/G50542.1) · [Reference fixtures and inputs](https://github.com/bnelabs/telludeck/blob/main/tests/fixtures/metapelite-magemin-v2.1.0.json)

The [Whetstone Lake field comparison](Whetstone-Lake.md) runs separate XRF and thin-section-derived bulk compositions against published specimen observations.

### Model versions for reproducible calculations

New requests default to `metapelite-gibbs-minimization/v2`. The phase activity logarithms use binary64 range reduction and the 13 odd terms of the logarithm series through degree 25. The tectonic thermal relaxation and linked column use reduced degree-16 Taylor evaluations for the exponential, with a small-argument series for its difference from one. Both use fixed evaluation order and a two-part value of log(2). These calculations keep the same phase library, physical inputs, and search and replay tolerances as v1. The coupled and thermal methods identify the v2 arithmetic in their output. The volume derivative retains its original formula identifier. [Logarithm series](https://dlmf.nist.gov/4.6.E4) · [Exponential series](https://dlmf.nist.gov/4.2.E19) · [Rust system floating-point functions](https://doc.rust-lang.org/std/primitive.f64.html#method.ln)

For v2 project evidence, nearest-point and nearest-line queries evaluate the latitude cosine with a degree-20 series over ±90° and use the square root of the summed planar squares. The geographic approximation and search radius are the same. This fixes the arithmetic used for proximity metadata in the replay document. Legacy v1 uses system floating-point functions, whose final digits can vary with the math library. Numerical branches in the phase search can magnify those differences. An explicit model upgrade recalculates the project and provides a digest-based comparison. The existing 80 independent MAGEMin controls pass the phase agreement and mass-balance checks with v2. [Numerical and migration verification](Compatibility.md#cross-platform-scientific-replay)

### Sampled pressure–temperature diagrams

`metapelite-rectangular-sampling/v1` evaluates an 11-pressure by 17-temperature grid around the path. It extends 0.12 GPa and 45 °C past the path extrema where the calibration permits. Independent calculations use the path water and ferric fraction, water varied by ±1 g per 100 g dry, and ferric fraction varied by ±0.05 at fixed total Fe. The sweep values are clipped to the allowed input bounds and duplicated endpoints are omitted.

Each cell uses four directly evaluated corners. A phase-change bracket appears when their assemblages differ at a 0.10 wt% cutoff, or when a corner phase is within 0.02 weight percentage points of that cutoff. A solver search limit or an unavailable corner has its own mark. Agreement records the sampled corners. Finer phase fields can occur between samples. The plotted bracket widths follow grid spacing and the thresholds above. They express discretization and phase-presence sensitivity.

The calibration workflow runs separately from the Rust app. Build `tools/sample_metapelite_thermodynamics.c` against the headers and dynamic library from [MAGEMin 2.1.0](https://github.com/ComputationalThermodynamics/MAGEMin/releases/tag/v2.1.0) at revision `129845602aa559731b6b0146e4581bd0e75a2642`, with its normal library search paths. Pass the sampler executable and output path to `tools/prepare_metapelite_thermodynamics.py`. The data preparation was run with NumPy 2.4.6 and SciPy 1.17.1. The packaged app uses the resulting numeric file.

## Metabasite equilibrium

The calibrated Acebuches amphibolite grid stores 385 reference equilibria with amphibole, augitic clinopyroxene and silicate melt as permitted by pressure and temperature. The independent 16LZWX2 grid adds 41 equilibria at 1.50 GPa and records held-out comparisons of phase appearance, chemistry and melt. The 16LZWX2 pressure is above the solution model's published calibration range. [Model domain and capsule verification](Metabasite.md)

## Coupled burial and phase extraction

`burial-column-equilibrium-extraction/v1` integrates pressure over the prescribed burial depth and advances a transient conductive and advective heat equation. Each equilibrium sees the parcel's current pressure, temperature and normalized retained component masses. Free aqueous fluid and melt each have a separate escape coefficient. Their predicted phase compositions determine which components leave the parcel. The result reports the 11 modeled components before and after extraction at every step. [Equations, inputs and validation](Coupled-Transect.md)

## Structural model

The calcite cell is expanded from the symmetry operators and fractional sites in CIF 9009668. Cartesian distances use the experimental cell lengths and angles. The conventional cell contains six CaCO₃ formula units and has volume about 368.37 Å³. The attached carbonate view searches neighboring periodic images for the three oxygen sites nearest one carbon. The viewer uses illustrative atom radii and bonds selected by geometric distance. [COD 9009668](https://www.crystallography.net/cod/9009668.html)
