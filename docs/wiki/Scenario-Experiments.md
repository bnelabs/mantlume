# Scenario experiments

Open **Simulation → Compare scenarios** in Mantlume 0.2.0-alpha.2. Start with the example, reuse your current water inputs, or open an experiment JSON file. Edit the cases in the app, run the comparison, and save the result as JSON. The comparison reports temperature, calcite dissolution or precipitation, and net reaction extent. The exported result includes every time frame, all seven aqueous species, calcium and carbon balance residuals, the request, and linked source observations.

The same computation is available with the CLI and local MCP. An AI harness can build case lists, inspect installed layers, submit comparisons, and explain changed outcomes. The solver, data lookup and file-based workflow run offline. See the provider's terms for how an online harness handles data sent to it. [Harness setup](Agent-Integration.md)

```sh
mantlume experiment examples/calcite-compare.json comparison.json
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
mantlume experiment examples/calcite-burren-terrain.json comparison.json
```

The initial parcel depth is surface elevation minus parcel elevation. The hypothesized displacement is positive upward. Each case uses the final depth and the prescribed surface temperature and geothermal gradient to calculate its reaction temperature. The cases have independent initial water compositions and represent conditions after the displacement. The ETOPO2 input is a coarse 2-arcminute grid. Use a local terrain source or an explicit measured depth for a local study. The Burren chemistry, parcel elevation and motion are synthetic assumptions.

## Scientific domain

The experiment covers buffered water and calcite at 5–60 °C, with a depth domain of 0–100 m for the geothermal input. The hydrostatic pressure estimate is included with the scenario. Thermodynamic coefficients use the 0.101325 MPa reference. Saline activities, redox, groundwater flow, gas exchange, reaction networks, and time-dependent tectonic forces require additional process models. Model-generated data can support training an emulator within a declared domain. A research release for that use needs held-out tests, uncertainty estimates and checks against the physical solver. [Methods and benchmark](Methods.md)
