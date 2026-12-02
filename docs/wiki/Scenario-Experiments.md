# Scenario experiments

Open **Simulation → Compare scenarios** in TelluDeck. Choose buffered calcite, sulfate mineral equilibrium, Apollo trace-element petrology, a metamorphic pressure–temperature path or the published Glen Roy reference grid. Start with a built-in example, reuse your current calcite water inputs, or open an experiment JSON file. Edit and run cases in the app, then save the full JSON report.

The same computation is available with the CLI and local MCP. An AI harness can build case lists, inspect installed layers, submit comparisons, and explain changed outcomes. The solver, data lookup and file-based workflow run offline. See the provider's terms for how an online harness handles data sent to it. [Harness setup](Agent-Integration.md)

## Buffered calcite

```sh
telludeck experiment examples/calcite-compare.json comparison.json
```

The tutorial uses identical synthetic water in two cases. At 15 °C it dissolves about 0.347 mmol of calcite per kg water over 24 hours. At 50 °C it precipitates about 0.122 mmol/kg. The two outcomes follow from the temperature-dependent distribution of dissolved carbonate species and calcite solubility under prescribed pH and ionic strength.

## Inputs and provenance

| Field | What it supplies |
| --- | --- |
| `format` | `mantlume-calcite-experiment/1`. |
| `water` | A lab, field or assumption source string and all eight calcite input values. Enter measured pH, total dissolved calcium and total inorganic carbon in mol/kg water, together with prescribed ionic strength, solid calcite amount, reactive surface area, rate and run duration. |
| `cases` | One to sixteen named cases. Supply a temperature in °C, or a shallow geothermal configuration. Optional `inputs` override any of the eight water and reaction values for that case. |
| `site` | Earth latitude and east longitude in decimal degrees. Required for atlas evidence or elevation bindings. |
| `evidence` | Atlas references with `pack`, `version`, `layer` and a stated `purpose`. The result retains exact matching polygon records, nearby line or point records, or numerical cell values with publisher metadata. A missing match is kept as a missing observation. |
| `frames` | Optional integer count from 2 to 181 per case, default 41. |

Stratigraphy and structure can support a hypothesis about mineral availability, faulting or displacement. Supply the reaction inventory and kinetic parameters from an assay, experiment or stated hypothesis. Each evidence field stays with the result so another researcher can review what supported the choice.

## Use a measured terrain layer

Install the Geological Survey Ireland pack and the global NOAA ETOPO2 terrain pack to run the Burren example. In a geothermal case, choose an explicit `initial_depth_m` or provide a `terrain` reference with `pack`, `version`, `layer`, `datum` and `parcel_elevation_m`. For an explicit terrain binding, the datum must match the terrain grid exactly and the user-supplied parcel elevation must use that datum. Version 1 of ETOPO2 uses `ETOPO2v2c sea-level reference`. Other prepared packs can mark a metre grid with `"quantity": "surface-elevation"`.

```sh
export MANTLUME_ATLAS_PACKS="/absolute/path/to/earth-ireland-gsi-100k:/absolute/path/to/earth-relief-etopo2"
telludeck experiment examples/calcite-burren-terrain.json comparison.json
```

The initial parcel depth is surface elevation minus parcel elevation. The hypothesized displacement is positive upward. Each case uses the final depth and the prescribed surface temperature and geothermal gradient to calculate its reaction temperature. The cases have independent initial water compositions and represent conditions after the displacement. The ETOPO2 input is a coarse 2-arcminute grid. Use a local terrain source or an explicit measured depth for a local study. The Burren chemistry, parcel elevation and motion are synthetic assumptions.

## Scientific domain

The calcite experiment covers buffered water and calcite at 5–60 °C, with a depth domain of 0–100 m for the geothermal input. The hydrostatic pressure estimate is included with the scenario. Thermodynamic coefficients use the 0.101325 MPa reference. The export includes every time frame, seven aqueous species, calcium and carbon balance residuals and linked source observations. [Methods and benchmark](Methods.md)

## Sulfate waters and minerals

```sh
telludeck experiment examples/sulfate-mixing.json sulfate-results.json
```

Use one measured or assumed water, or provide two endmembers and `fraction_b`, the second endmember's fraction of the water mass. Each water supplies `calcium_molkg`, `barium_molkg`, `strontium_molkg` and `sulfate_molkg` with a source string. Each case supplies temperature, `ph` and `ionic_strength_molkg`. Specify `solids_molkg` when initially present minerals can dissolve and `equilibrate` to select permitted phases. All four minerals can equilibrate by default. The solver reports species, phase inventories, saturation indices and elemental closure.

The example uses synthetic water. For the 50:50 mix it places 3.272 mmol/kg into gypsum at 15 °C and 3.187 mmol/kg into anhydrite at 58 °C. Barite and celestite compete for the same sulfate pool. This is a fixed-pH, fixed-ionic-strength equilibrium calculation for 5–60 °C and ionic strength up to 0.1 mol/kg water. [Aqueous and mineral equations](Methods.md)

## Igneous trace elements

```sh
telludeck experiment examples/apollo-15555-trace.json trace-results.json
```

The example starts from ten trace concentrations for Apollo 15 sample 15555, from the first Ryder and Schuraytz INAA column in the NASA Lunar Sample Compendium Table 1c. The mineral–melt coefficients and reported errors use five records from Haupt et al. Table 4. The record IDs, experimental temperature, pressure and oxygen fugacity travel with the input. The selection and JSON formatting adapt the published laboratory table under CC BY 4.0. [NASA sample record](https://curator.jsc.nasa.gov/lunar/lsc/15555.pdf) · [Ryder and Schuraytz](https://doi.org/10.1029/2000JE001368) · [Haupt et al.](https://doi.org/10.1007/s00410-024-02118-z) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)

Choose `batch-melting`, `fractional-melting` or `rayleigh-crystallization`. `melt_fraction` is the aggregate extracted mass fraction for the melting cases, and the liquid mass fraction that remains for crystallization. For every case, `modes` selects mineral/melt coefficient records and solid mass fractions that sum to one. Supply a coefficient for each modeled element in each selected mineral. The CHV-E282 example uses the reported clinopyroxene and pigeonite proportions normalized over those two phases. The output contains melt and solid compositions, inventories, and sensitivity to the reported coefficient errors. This is a fixed-mode comparison around a measured bulk composition. The broader Apollo sample and lab experiments can support more detailed models once phase stability and path-dependent calibration are available. [Trace-model equations](Methods.md)

## Formation-bound metamorphic path

```sh
telludeck experiment examples/glen-roy-metamorphic-path.json path-results.json
```

The built-in Scotland case identifies Leven Schist Formation at a published Glen Roy sample site. The pinned 1:50,000 BGS point response is available offline. UGR0 is the sillimanite-rich sample with a measured 1.6 vol%. Change `material.reference_sample` to `UGR1` to run the adjacent 0.1 vol% specimen with the same path. This changes the available quantity by a factor of 16. Both specimens have the same equilibrium phase at the same conditions because the three candidate minerals share the formula Al₂SiO₅. The crosswalk uses the National Grid location reported in the 2019 sample paper and retains the survey's formation code and original attributes. [BGS map](https://www.bgs.ac.uk/technologies/web-map-services-wms/web-map-services-geology-50k/) · [University of Glasgow measurements](https://eprints.gla.ac.uk/174319/7/174319.pdf)

| Input | Role |
| --- | --- |
| `site` | Latitude and east longitude in decimal degrees. Use the fixture coordinates with the cached Glen Roy record. |
| `formation` | For a new site, supply `pack`, `version`, `layer`, numeric `feature_id` and the polygon's `attributes.code` as `unit_code`. Use `telludeck atlas inspect` or `inspect_atlas_packs` to find the original feature. The requested polygon must contain the coordinate and match the code. |
| `material` | With a custom formation polygon, supply `sample_id`, `source`, positive `volume_percent`, and measured `mineral` as `andalusite`, `kyanite` or `sillimanite`. The measurement belongs to the specified sample and provides its reactive pool. |
| `tectonics` | A source or assumption, a constant `density_kg_m3` and 2–12 `knots`. Each knot has a name, depth in km and elapsed time in Myr. Time starts at zero and increases. Depth is positive down from the prescribed rock-column surface. |
| `tectonics.thermal` | Initial and surface temperatures in °C, `geotherm_c_per_km` and `relaxation_myr`. Omit this object to prescribe `temperature_c` at every knot and interpolate linearly. |
| `evidence` | Optional pinned map layers, including mapped faults and structures, for reviewing the chosen path. |
| `steps_per_segment` | Optional integer 4–64, default 24. Denser output narrows resolved switch brackets. |

At the example's initial waypoint the stable phase is andalusite. Burial to 24 km increases pressure to 0.647 GPa with a temperature of about 496 °C, favoring kyanite. Continued heating at the same depth reaches about 675 °C and favors sillimanite. The exhumed and cooled end of the path returns to andalusite in equilibrium. The depths, times, geotherm and density characterize an illustrative path. The result describes a closed Al₂SiO₅ mineral pool in the schist. A natural rock can retain minerals from earlier conditions and exchange Al and Si with other phases. [Equations, domain and lab comparisons](Methods.md#formation-bound-metamorphic-path)

## Glen Roy whole-rock assemblages

Open **Simulation → Compare scenarios → Glen Roy whole-rock reference grid** to replay the fixed bulk reference and edit its burial, heating and exhumation path.

```sh
telludeck experiment examples/glen-roy-whole-rock-path.json glen-roy-assemblages.json
```

This path reuses the Leven Schist Formation and the illustrative burial and exhumation history. Its bulk chemistry is the published regional mean for Glen Roy metapelite. The report preserves the original oxide values, the normalized modeled bulk and the observed UGR0 and UGR1 mineral modes. The chart and `phases` fields show the modeled minerals together, with weight percentages and oxide contributions. The Glasgow observations are thin-section volume percentages recorded separately from the calculations. [Durham XRF study](https://doi.org/10.1144/gsjgs.139.1.0071) · [Glasgow mineral modes](https://doi.org/10.1111/jmg.12467)

Edit the burial depths, timing, density and thermal parameters or supply a temperature at each waypoint. The equilibrium grid covers 0.20–1.00 GPa and 420–720 °C. `bulk_reference` pins the measured composition and the H₂O and iron assumptions used to prepare that grid. Every frame carries a reference state, a mass-balanced interpolation or a phase-boundary bracket. A boundary frame returns the neighboring assemblages and their respective phase amounts. The chart leaves these intervals blank. [Equilibrium method and scope](Methods.md#glen-roy-whole-rock-equilibria)

## Calculate equilibrium for your own whole-rock assay

Open **Simulation → Whole-rock equilibrium**. The initial assay is the measured Glen Roy Leven Schist mean. Use **Import assay CSV** to load one local assay. Set water and iron oxidation in the two fields above the JSON. Edit the path knots in the JSON, then choose **Calculate assemblages**. A waypoint lists the coexisting mineral, fluid and melt amounts in weight percent of the modeled wet bulk. **Save JSON** exports every sampled point, including oxide balances and the original inputs. If the assay has coordinates, **Show site in Atlas** returns to that point.

```sh
telludeck experiment examples/metapelite-path.json glen-roy-live.json
telludeck whole-rock examples/metapelite-assay.csv examples/metapelite-path.json custom-result.json
```

| Input | Units and behavior |
| --- | --- |
| `bulk.oxides_wt_percent` | Dry weights on the assay's reported scale. Supported oxides are SiO₂, Al₂O₃, CaO, MgO, K₂O, Na₂O, TiO₂ and MnO, with iron supplied as `FeO_total`, `Fe2O3_total`, or separate `FeO` and `Fe2O3`. Omitted supported oxides contribute zero. |
| `bulk.excluded_wt_percent` | Record reported components such as P₂O₅, CO₂ or loss on ignition. They remain in the saved assay metadata outside the equilibrium inventory. A blank or below-detection result should be assessed before treating it as zero. |
| `conditions.h2o_g_per_100g_dry` | Total retained water in grams per 100 g of modeled dry oxides, including water held in minerals. Supply an explicit value from 0 to 25. |
| `conditions.fe3_fraction` | Fraction from 0 to 1 of total iron initially supplied as ferric Fe. Leave blank in the app or omit in JSON to derive it from a speciated iron assay. With total-iron measurements, supply this fraction explicitly. |
| `path.knots` | 2–12 named control points with `elapsed_myr`, `pressure_gpa` and `temperature_c`. Time starts at zero. Intermediates are sampled along straight segments. Set `steps_per_segment` to an integer from 1 to 64, default 8. |
| `tectonics` | Alternatively use the depth, density and thermal-path inputs from the formation-bound model. |
| `site`, `formation`, `evidence` | Optional context. A pinned formation query verifies the mapped unit. The imported assay supplies the chemistry. |

The CSV needs `sample_id` and `source`. Use the same oxide keys as the JSON and prefix excluded columns with `exclude_` (for example `exclude_P2O5`). Optional `h2o_g_per_100g_dry`, `fe3_fraction` and `conditions_source` can supply the model conditions directly. A supplied `latitude` and `longitude` pair replaces the example location. The provided CSV uses the published worldwide median pelite, a ferric fraction of 0.23 from the speciated subset, and an assumed 3 g of retained water per 100 g dry. [Example CSV](https://github.com/bnelabs/telludeck/blob/main/examples/metapelite-assay.csv) · [Published analyses](https://doi.org/10.1130/G50542.1)

The present calibration targets metapelitic rocks at **0.20–1.00 GPa and 420–720 °C**. Every point is a separate closed-system equilibrium at the specified chemical inventory and P–T. A phase appearance along the sampled path brackets a change between frames. Refine the sampling to investigate the bracket. Each report includes the modeled bulk and numerical diagnostics for interpretation. [Whole-rock method and validation](Methods.md#user-supplied-whole-rock-equilibrium)

### Inspect a pressure–temperature diagram

Choose **Phase diagram** after calculating a live whole-rock path. Select the original chemistry, a water section or a ferric-iron section from the dropdown. The white line and waypoint marks track the supplied path. Click a cell to inspect its P–T ranges and the assemblages at its corners. Hatching marks phase brackets, search limits and unavailable evaluations. **Save diagram JSON** exports all sections and the path request after computation finishes.

```sh
telludeck phase-diagram examples/whetstone-g2-made.json /tmp/whetstone-g2-diagram.json
```

Choose **Simulation → Compare scenarios → Whetstone Lake G2 · local bulk** for this path in the app. [Diagram method](Methods.md#sampled-pressuretemperature-diagrams) · [Field comparison](Whetstone-Lake.md)
