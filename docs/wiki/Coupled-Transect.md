# Whetstone Lake burial and extraction

Palikoi 0.5.0 follows G2 (field specimen JFW-26) through a modeled burial, residence and exhumation sequence. The offline project binds the measured assay and sampling location to the Flinton Group polygon `67580` (`2011_OGS_FID_020490`) from the Ontario Grenville pack. The native result shows phase mass fractions and final retained, fluid and melt masses. The project JSON carries all frames, phase chemistries, stepwise removals and source records. [Release and saved projects](https://github.com/bnelabs/palikoi/releases/tag/v0.5.0) · [Project format](Projects.md)

## Field controls and scenario inputs

The approximately 148 m transect uses four documented layer 3 stations on the west shore. The coordinates are the source geographic values to five decimals. The assay pack retains the original UTM position. The setup checks that the assay's sample ID and geographic position match a station within 0.0001° in each axis. The 1:250,000 survey supplies regional context. The specimen coordinates come from the field table. [Fig. 1c and Whetstone Lake area](https://doi.org/10.1093/petrology/egad071) · [Forshaw Table B.1](https://hdl.handle.net/1880/114190) · [CGMC Open File 9169](https://doi.org/10.4095/pf995j5tgu)

| Station | NAD83 UTM zone 18 easting / northing (m) | Published latitude / longitude (°) |
| --- | --- | --- |
| JFW-29 | 277848 / 4951651 | 44.68382 / −77.80325 |
| JFW-28 | 277844 / 4951689 | 44.68416 / −77.80332 |
| JFW-26 | 277807 / 4951720 | 44.68443 / −77.80380 |
| JFW-24 | 277782 / 4951784 | 44.68500 / −77.80414 |

The project uses JFW-26's Table B.4 dry whole-rock XRF and titration, which report 5.80 wt% FeO and 1.64 wt% Fe₂O₃. These give an initial ferric fraction of 0.20282 on a molar Fe basis. The model converts iron to FeO equivalent and a signed excess-oxygen component. It normalizes the included dry oxides and adds 4 g H₂O per 100 g modeled dry oxides as a scenario input. Analytical uncertainties and in-situ retained water are unreported for JFW-26. The assay retains the reported P₂O₅ and loss on ignition as separate fields. [Table B.4](https://hdl.handle.net/1880/114190) · [Oxide and phase-volume basis](Methods.md#user-supplied-whole-rock-equilibrium)

Forshaw and Pattison chose 0.75 GPa and 620 °C for comparison of G2's measured mineralogy and calibrated both of their G2 bulks to 0.05 ferric Fe. The burial experiment retains the measured iron basis. The 1061 Ma and 1006 Ma endpoints use the regional titanite dates and hornblende cooling ages summarized by the authors. The depth knots and intervening ages are prescribed scenario values. The sample-specific depth–time history, basal temperature and permeability are unreported. The starting depth is 22 km. The parcel buries to 28.4 km over 20 Myr, resides there for 12 Myr, and exhumes to 21.6 km by 55 Myr. The model covers the metamorphic segment through early exhumation. [G2 comparison conditions and regional setting](https://doi.org/10.1093/petrology/egad071) · [Regional geochronology](https://doi.org/10.1007/BF00307862) · [Hornblende cooling ages](https://doi.org/10.1007/BF00310739)

## Thermal and mass models

`burial-column-equilibrium-extraction/v1` calculates lithostatic pressure in GPa as `0.0001 + 10⁻⁹ g ∫ρ(z) dz`, with `g = 9.80665 m/s²` and depth in metres. The assumed densities are 2670 kg/m³ to 10 km, 2750 kg/m³ to 40 km and 2850 kg/m³ below that. The 48 km thermal column has 96 equal cells and fixed 15 °C and 1020 °C boundary temperatures. Conductivity is 2.65 W/(m·K) and volumetric heat capacity is 2.8 MJ/(m³·K). Heat production is 0.70 µW/m³ at the surface and decays exponentially over 18 km. The basal boundary was selected to reproduce the approximate G2 comparison temperature.

`column-backward-euler-upwind/v1` advances `C(∂T/∂t + v ∂T/∂z) = k ∂²T/∂z² + A(z)`, where `C` is volumetric heat capacity, `k` is conductivity, and `v` is the interval's prescribed parcel velocity applied throughout the vertical column, positive downward. The initial profile is the steady conductive solution with the stated heat source and fixed boundaries. The solver uses centered diffusion, upwind advection and backward Euler time steps, and linearly samples the column at the parcel depth. The one-dimensional model has fixed layer geometry. It neglects lateral heat flow, latent heat and heat carried away by extracted phases. [Regional metamorphic heat transport](https://doi.org/10.1093/petrology/25.4.894)

The portable `column-backward-euler-upwind/v2` uses the same heat equation with deterministic evaluation of its exponential terms. It remains the default for newly calculated coupled paths. [Portable model arithmetic](Methods.md#model-versions-for-reproducible-calculations)

Each frame minimizes Gibbs energy on the retained rock at the calculated P–T, within the existing 0.20–1.00 GPa and 420–720 °C metapelite domain. For a phase with escape coefficient `r` the removed fraction of its mass is `1 − exp(−r Δt)`. Rates are 0.045 Myr⁻¹ for free H₂O and 0.18 Myr⁻¹ for silicate liquid. These rates parameterize drainage. The ledger subtracts each phase's removed components, including melt-borne H₂O and iron's excess-oxygen basis component. The next equilibrium normalizes the remaining masses for the solve. The ledger uses kg per initial kg of modeled wet bulk, and phase modes are relative to the wet parcel mass before removal. [Equilibrium calibration and phases](Methods.md#user-supplied-whole-rock-equilibrium)

## Optional heat exchange and garnet fractionation

Set `coupled_model` in the project setup's `experiment` to `burial-column-equilibrium-extraction/v3` to track the heat budget and sequestered cores. The portable v2 equilibrium solver supplies the phase amounts. The following settings activate reaction heat, transport of extracted enthalpy relative to a prescribed receiver, and 50% garnet-core isolation. The value and receiver temperature are scenario inputs. The setup retains the source locations, units and vertical reference of the original transect.

```json
{
  "coupled_model": "burial-column-equilibrium-extraction/v3",
  "thermal_coupling": {
    "reaction_heat": true,
    "extraction_sink_temperature_c": 420,
    "initial_parcel_kg_m2": 100000,
    "source": "Sensitivity control with prescribed parcel loading and receiver temperature."
  },
  "fractionation": {
    "phases": ["g"],
    "isolation_fraction": 0.5,
    "mode": "prograde-growth-only"
  }
}
```

The two input blocks are optional. In `thermal_coupling`, `reaction_heat` defaults to false. An `extraction_sink_temperature_c` inside the calibration activates the extracted-fluid and melt terms. `initial_parcel_kg_m2` is the mass of the initial wet parcel per square metre. It sets the strength of the temperature feedback without changing the chemical inventory. The calculation assumes fixed volumetric heat capacity and applies the energy pulse at the nearest interior column node.

The solver computes each active pseudocompound's molar enthalpy with `H = G − T(∂G/∂T)ₚ` using kelvin and the analytic derivatives of the calibrated Gibbs coefficients. Standard-state and excess contributions are included. Configurational activities and other terms proportional to absolute temperature cancel. Reaction heat uses the change from the surviving matrix assemblage of the previous frame to the newly equilibrated assemblage, both evaluated at the new P–T. Extracted heat uses the enthalpy of the removed compositions relative to the same compositions at the receiver temperature and extraction pressure.

`column-backward-euler-upwind-enthalpy/v2` first solves conductive, advective and radiogenic heat transport over the interval. It samples the arriving parcel's temperature, equilibrates the phases, then deposits the reaction and extraction energy in the column. The reported `temperature_c` is the temperature used for equilibrium. `parcel_temperature_after_source_c` records the temperature after the energy pulse for the next interval. The heat ledger reports storage change, boundary fluxes, radiogenic input, reaction and extraction terms, and the signed residual in J/m² and equivalent °C for one cell. Temperature paths agree bit for bit with portable v2 when both models use the same thermal inputs and the heat source terms are zero.

At a warming frame, positive garnet growth is the current garnet mass minus the garnet remaining in the reactive matrix after the previous frame. The isolation fraction transfers that share of the growth, using the modeled garnet composition, to a conserved oxide ledger. The initial assemblage and cooling frames set the available matrix garnet for later comparisons. Cores remain in the total mass balance through all later frames. The v3 ledger checks that retained matrix, isolated cores, extracted fluid and extracted melt sum to 1 kg per initial kg. The derivative calibration digest, heat-method identifier and unreported energy uncertainty travel with the results. [CSV fields and replay compatibility](Compatibility.md) · [Study sensitivity receipts](Study-Workspace.md)

## Results

| Project | Peak T (°C) | P at peak T (GPa) | Final retained (g/kg) | Cumulative free fluid (g/kg) | Cumulative melt (g/kg) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Reference | 620.515 | 0.73423 | 978.943 | 21.057 | 0 |
| Warmer basal boundary | 713.571 | 0.73423 | 921.321 | 21.053 | 57.625 |

Both projects reach maximum overburden of 0.75815 GPa at 20 Myr and peak temperature at 35 Myr, during decompression. The reference changes from a chlorite-, epidote- and mica-bearing assemblage to a biotite–staurolite assemblage before chlorite returns during cooling. At the thermal peak it yields 4.98 solid vol% staurolite and 33.00 solid vol% plagioclase. JFW-26's published modes are 26.20 ± 3 and 22.80 ± 3 vol%, respectively. Garnet is observed and absent in the peak-temperature frame. The thermal scenario matches the approximate G2 comparison conditions with substantial phase-mode discrepancies. [Measured modes and closed-path comparisons](Whetstone-Lake.md) · [Study Fig. 12 and G2 discussion](https://doi.org/10.1093/petrology/egad071)

The warmer scenario raises the basal boundary to 1180 °C with the same chemistry, depths and rates. It first resolves melt at 30 Myr and reaches 7.08 wt% melt before extraction at 32 Myr. This verifies the changing component inventory with both removal streams active. It is a thermal sensitivity case for the measured bulk. [Machine-readable verification](https://github.com/bnelabs/palikoi/releases/download/v0.5.0/coupled-verification.json)

### G2 heat and garnet sensitivity

Use the reference G2 setup and the optional inputs above. Run the portable column once with the archived assumptions, then enable the heat and fractionation blocks independently and together. The fine case halves both maximum time steps. The mineral modes are modeled wt% of the reactive wet bulk at the peak-temperature frame before that frame's removal. Core mass is the cumulative value at the end of exhumation.

| Case | Peak T (°C) | Staurolite (wt%) | Garnet (wt%) | Sillimanite (wt%) | Sequestered cores (g/kg initial bulk) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Portable reference | 620.515 | 6.451 | 0 | 0 | 0 |
| Heat exchange only | 620.497 | 6.451 | 0 | 0 | 0 |
| Garnet isolation only | 620.515 | 6.274 | 0 | 0 | 4.517 |
| Both | 620.497 | 6.277 | 0 | 0 | 4.427 |
| Both with half steps | 620.721 | 6.250 | 0 | 0 | 5.128 |
| Both with quarter steps | 620.844 | 6.252 | 0 | 0 | 5.185 |

In the combined case the maximum component residual was `4.597017211338539e-17 kg/kg`. The maximum absolute energy residual was `1.089228903874755 J/m²` or `7.780206456248249e-10 °C` for one column cell. The half-step residuals were `1.0560129160008813e-16 kg/kg` and `0.8151081064715981 J/m²`. Halving the steps changed the peak by +0.2234 °C. The temperature shift from enabling both terms at the original steps was −0.0180 °C. The sensitivity of the isolated mass to sampling remains visible. [West Buchan comparison](Buchan-Transect.md#heat-and-garnet-sensitivity)

The quarter-step replay uses 0.0625 Myr thermal steps and 0.25 Myr equilibrium steps, with the same 96-cell column. Peak staurolite is 4.82 solid vol% against 26.2 ± 3 vol% measured. The maximum absolute energy residual is 0.855 J/m². The largest refinements in peak temperature exceed the temperature shift from enabling the heat terms at the original resolution. [Whetstone field comparisons](Whetstone-Lake.md)

The warmer boundary case with both options enabled reached 713.525 °C and exercised both extraction heat terms. The largest per-step heat losses were `5.653187294205812e7 J/m²` to fluid and `5.513019202276723e8 J/m²` to melt. The maximum absolute energy residual was `1.2566592395305634 J/m²` and the maximum component residual was `2.0729945537922845e-16 kg/kg`.

## Analytical and numerical checks

1. The conductive benchmark adds an 80 °C sine perturbation to a linear temperature profile with fixed endpoints and zero advection and heating. The exact amplitude decays by `exp[−(k/C)(π/L)²t]`. At 8 Myr on a 192-cell grid, maximum absolute errors were 0.4651, 0.2344 and 0.1179 °C for steps of 0.25, 0.125 and 0.0625 Myr. The steady advective exponential profile at ±0.32 km/Myr had a maximum error of 0.06085 °C after 10 Myr.
2. At shared times in the warmer project, halving the thermal step from 0.50 to 0.25 Myr changed temperatures by at most 0.600 °C. Halving to 0.125 Myr reduced that difference to 0.306 °C. With the thermal step at 0.125 Myr, changing the equilibrium step from 1 to 0.5, 0.25 and 0.125 Myr yielded 58.281, 58.513, 58.250 and 58.092 g extracted melt per initial kg, respectively. The first sampled melt shifted from 30.0 to 29.125 Myr. Melt onset and integrated extraction have some time-step sensitivity.
3. The independent ledger replay recalculates layer pressure, reconstructs the bulk from phase component masses, and checks each subsequent starting bulk against the preceding removal. Across the published projects and refinement runs, the maximum inventory residual was `6.04e−16 kg` per initial kg for any component, and the maximum phase reconstruction residual was `2.83e−10` weight percentage points. There were zero search-limit flags. Both distributed projects reopened byte for byte locally with networking denied.

The results compare numerical solutions and audit the model's mass bookkeeping. The drainage coefficients, field path and water content remain scenario inputs. [Verification report](https://github.com/bnelabs/palikoi/releases/download/v0.5.0/coupled-verification.json) · [Independent ledger and refinement checks](https://github.com/bnelabs/palikoi/blob/v0.5.0/tools/validate_coupled_transect.py)

## Offline replay

Install the Ontario Grenville pack and choose **Simulation → Compare scenarios → Whetstone Lake burial and extraction**. Use **Import** to replay either downloaded project. To generate a project from the source setup, run the following from the repository root with the pack extracted locally. [Pack installation](Atlas-Packs.md)

```sh
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi-transect-build.XXXXXX")
report_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi-transect-results.XXXXXX")
export CARGO_TARGET_DIR="$build_dir"
export PALIKOI_ATLAS_PACKS=/path/to/earth-ontario-grenville
cargo test --locked --offline -- --nocapture > "$report_dir/cargo-tests.log"
cargo build --release --locked --offline
palikoi="$build_dir/release/palikoi"
"$palikoi" project save examples/whetstone-g2-coupled-setup.json "$report_dir/whetstone-g2-project.json"
"$palikoi" project open "$report_dir/whetstone-g2-project.json" "$report_dir/replay.json"
python3 tools/validate_coupled_transect.py "$palikoi" "$PALIKOI_ATLAS_PACKS" "$report_dir" "$report_dir/cargo-tests.log"
```

The verification script uses Python's standard library as a preparation and test tool. The app and project replay use the dependency-free Rust executable.
