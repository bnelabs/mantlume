# Amphibolite capsule benchmarks

For the shared explicit-calibration phase solver, see [Igneous petrology](Igneous-Petrology.md).

The Acebuches and 16LZWX2 cases compare fixed-composition equilibria with published measurements from separate experimental capsules. Each uses the pressure, temperature, and material recorded in its own source.

## Acebuches amphibolite equilibrium

Open **Simulation → Compare scenarios → Acebuches amphibolite equilibrium**. Edit the pressure and temperature knots to sample the fixed-composition grid. The JSON records weight and volume fractions, phase chemistry, component masses and the pressure–temperature points that support each evaluation. The same path runs in the CLI and MCP. Current previews load the exact grid from the local reference-data directory. [Palikoi 0.3.0 downloads](https://github.com/bnelabs/palikoi/releases/tag/v0.3.0) · [Reference data setup](Release-Data.md)

```sh
palikoi experiment examples/acebuches-metabasite-path.json /tmp/acebuches-result.json
```

### Starting composition and calibration

The Acebuches amphibolite comes from the Aracena metamorphic belt in Spain. Its initial modal measurements are 49 vol% hornblende, 46 vol% plagioclase and 5 vol% ilmenite. The Table 1 footnote expresses total whole-rock iron as Fe₂O₃. Preparation converts its iron moles to the FeO plus excess-oxygen model basis. The reported 0.22 wt% MnO is outside the ten-component `mb` system and remains in the assay's excluded inventory. Bulk water and Fe³⁺/ΣFe were unreported. The reference grid uses 0.65 g H₂O per 100 g modeled dry oxides, guided by the small amount of melt at 850 °C, and an assumed 0.10 ferric fraction. [Primary experiments and assay](https://doi.org/10.2138/am-2001-11-1208) · [Source table, composition and experiment fixture](https://github.com/bnelabs/palikoi/blob/main/tests/fixtures/acebuches-lopez-castro.json)

The `acebuches-fixed-bulk-magemin-grid/v1` calculation uses 385 equilibria between 0.55 and 0.65 GPa at 0.01 GPa spacing and 780–950 °C at 5 °C spacing. MAGEMin 2.1.0 `mb` applies the Green et al. activity–composition models and Holland–Powell `tc_ds62` data. This grid selects the augitic clinopyroxene and standard ilmenite models. Each phase stores its component masses and volume per kg of modeled bulk, computed from the reference density. The reader interpolates extensive phase values only within a shared assemblage and computes volume and chemistry by renormalizing the interpolated phase inventories. If the corners disagree, the result records their assemblages and weights as separate candidate states. [Green et al. (2016)](https://doi.org/10.1111/jmg.12211) · [MAGEMin method](https://doi.org/10.1029/2022GC010427) · [Acebuches model and table digests](../release-data-sources.json)

### Capsule comparisons at 0.60 GPa

The four waypoints sample separate experimental capsules. The displayed elapsed values order the comparison. All published target phases are recovered at 850 and 900 °C, and the 800 °C state is melt-free at the 0.10 wt% threshold. The augitic clinopyroxene prediction at 800 °C is earlier than the experiment. The data place the first observed melt between 800 and 850 °C, with incremental heating estimating 826 °C. The packaged comparison retains the 950 °C run to show the size of the disagreement at higher melt fraction. [Table 1, Figures 2 and 4](https://doi.org/10.2138/am-2001-11-1208)

| Capsule | Temperature | Observed melt | Modeled melt | Observed versus modeled clinopyroxene |
| --- | ---: | ---: | ---: | --- |
| SL-84 | 800 °C | 0 vol% | 0.00 vol% | Absent versus 14.26 vol% |
| SL-1 | 850 °C | ≈2 vol% | 1.54 vol% | About 5 versus 16.15 vol% |
| SL-18 | 900 °C | ≈4 vol% | 5.55 vol% | Present, modeled 18.81 vol% |
| SL-31 | 950 °C | 32 vol% | 14.10 vol% | About 11 versus 20.68 vol% |

Composition residuals use each phase's common measured dry oxides and total phase iron as FeO. At 850 °C, modeled clinopyroxene differs by −0.07 weight percentage points in CaO and +0.42 in MgO. At 900 °C these differences are +1.58 and −1.09 points. The calcic amphibole is systematically more aluminous. Its normalized Al₂O₃ differences are +4.99 points at 850 °C and +6.20 at 900 °C. Amphibole modes are low and clinopyroxene modes are high. The supported interpretation is limited to the presence of the phases and the scale of low-degree melting near the 850 and 900 °C experiments. First clinopyroxene appearance, precise amphibole chemistry and higher melt fractions remain unresolved. [Phase analyses and modal trends](https://doi.org/10.2138/am-2001-11-1208) · [Released comparison JSON](https://github.com/bnelabs/palikoi/releases/tag/v0.3.0)

Direct calculations at 0.60 GPa vary one bulk assumption at a time. Changing water from 0.65 to 0.25 or 1.05 g per 100 g dry bulk gives 1.91 or 22.31 vol% melt at 950 °C. The high-water case gives 7.28 and 13.06 vol% melt at 850 and 900 °C, against about 2 and 4 vol% measured. Changing Fe³⁺/ΣFe from 0.10 to 0.05 or 0.20 at baseline water gives 16.25 or 11.89 vol% melt at 950 °C. Each tested input choice underpredicts the 32 vol% high-temperature observation. [López and Castro (2001)](https://doi.org/10.2138/am-2001-11-1208)

### Numerical replay

Direct MAGEMin calculations at all 340 cell centers matched the grid's assemblages wherever interpolation resolved one. The ten cells flagged as phase boundaries included a corner matching the direct phase set at the 0.10 wt% threshold. The maximum resolved differences were 0.0106 percentage points for phase weight and volume. These checks verify the grid interpolation between its reference equilibria. The capsule comparisons constrain the experimental interpretation for this specific composition and pressure. [Preparation and verification files](https://github.com/bnelabs/palikoi/tree/main/tools)

Build `tools/sample_metabasite_equilibria.c` using headers from the pinned MAGEMin source revision and link to its v2.1.0 dynamic library. The Apple Silicon verification used the upstream MAGEMin JLL and its pinned NLopt 2.8.0 in a temporary preparation directory. Run `tools/prepare_metabasite_equilibria.py` with the sampler executable, output `.mtp`, manifest path and `--controls` report path. The tool checks the reconstructed bulk at each node. The distributed Rust workbench reads the precomputed values with no additional runtime. [MAGEMin v2.1.0](https://github.com/ComputationalThermodynamics/MAGEMin/releases/tag/v2.1.0) · [Reproduction tool](https://github.com/bnelabs/palikoi/blob/main/tools/prepare_metabasite_equilibria.py)

## Independent 16LZWX2 garnet amphibolite benchmark

Open **Simulation → Amphibolite benchmark** for the measured and modeled melt comparison. Use **Compare scenarios → 16LZWX2 garnet amphibolite · capsule benchmark** to edit the P–T waypoints. Run `palikoi experiment examples/16lzwx2-metabasite-path.json` for the same result offline. An exact capsule condition includes its observed modes, source phase chemistry and uncertainty. The other frames include the modeled equilibrium and its computational support.

Wang et al. ran four 168-hour capsules with the eastern Himalayan syntaxis garnet amphibolite 16LZWX2. They report XRF bulk oxides, phase weight modes from backscattered-electron images and phase densities, and electron microprobe compositions. The mode errors given below are one standard deviation across two or three images. The tabulated pressure is corrected for friction and the authors give ±10 °C thermocouple accuracy. Conventional mineral and glass thermometry estimates have their own fields in the source fixture. The capsules used no added water and unbuffered oxygen fugacity. [Wang et al. (2019), Tables 1–4](https://doi.org/10.1029/2019JB018392) · [CC BY 4.0 data](https://doi.org/10.6084/m9.figshare.10381931.v1)

The bundled `palikoi-16lzwx2-observations/v2` transcription corrects the R2055 clinopyroxene P₂O₅ standard deviation from 0.09 to 0.01 wt%, as recorded in Table 4, Sheet1 cell M18. The source file, bulk recipe and saved equilibrium grid retain separate digests. [Observation fixture](../../tests/fixtures/16lzwx2-wang.json) · [Input and source hashes](../release-data-sources.json)

The initial water estimate uses R159's measured 60 wt% amphibole and its dry microprobe composition, with one structural H₂O per amphibole formula normalized to 23 anhydrous oxygens. The estimate adds 1.2103 g H₂O per 100 g modeled dry oxides. Bulk Fe³⁺/ΣFe is assumed to be 0.10. The model omits 0.26 wt% MnO and 0.25 wt% P₂O₅ and converts total iron reported as Fe₂O₃ to its FeO plus excess-oxygen basis. The three melt runs remained held out when choosing baseline inputs. [16LZWX2 calculation digests](../release-data-sources.json)

`16lzwx2-fixed-bulk-magemin-grid/v1` has 41 equilibria from 800 to 1000 °C at 5 °C intervals and accepts only 1.50 GPa. That pressure exceeds the published 1.30 GPa calibration range of the Green et al. activity–composition models. Use this grid to evaluate model transfer to this composition and pressure. [Calibration limits](https://doi.org/10.1111/jmg.12211)

| Capsule | Nominal temperature | Measured melt | Modeled melt | Difference |
| --- | ---: | ---: | ---: | ---: |
| R159 · starting-mode control | 800 °C | Undetected | 7.92 wt% | Model predicts melt |
| R161 | 850 °C | 12 ± 2 wt% | 9.81 wt% | −2.19 points |
| R2054 | 900 °C | 22 ± 1 wt% | 12.50 wt% | −9.50 points |
| R2055 | 1000 °C | 26 ± 1 wt% | 22.88 wt% | −3.12 points |

Modeled melt is a mass fraction normalized over condensed phases. The observed values retain the published weight modes. Mean absolute melt error across the three held-out capsules is 4.94 weight percentage points, and all three differences exceed their respective reported one standard deviation. The nominal calculations recover the quantified phases of the three melting runs at a 0.10 wt% modeled detection threshold. Clinopyroxene appears too early in the 800 °C control and exceeds the observed mode by 19.99 points at 850 °C. Feldspar persists in the calculations at 900 and 1000 °C, and amphibole persists at 1000 °C. Zircon and apatite are outside the model's component basis.

On the common detected dry oxides, modeled melt SiO₂ differs by −6.39 points at 850 °C and −5.04 at 900 °C. Amphibole Al₂O₃ differs by +6.97 and +7.72 points at the same conditions. At 1000 °C the largest melt oxide residual is +3.53 points for FeO. The comparison uses garnet rims in the melted capsules. The measured glass H₂O estimates by difference remain available alongside modeled H₂O.

The maximum modeled oxide-balance residual across the four capsules is `7.04 × 10⁻⁷` weight percentage points. Of 40 direct off-grid checks, 38 had the same resolved assemblage, with phase-mass differences below 0.0039 points. The two phase-boundary cells each contained a candidate matching the direct equilibrium. Varying initial water by ±0.4 g per 100 g dry changes the predicted melt at 900 °C by −5.00 to +4.82 points. A ferric fraction of 0.05 or 0.20 changes it by +0.12 to +0.35 points. Changing capsule temperature by ±10 °C changes it by −0.63 to +0.69 points. These direct one-at-a-time runs quantify sensitivity to assumed inputs.

The same sampler prepares the held-out grid and the off-grid comparison inputs. The validation tool writes all mode and oxide residuals with the measurement basis and input sensitivity.

The paired capsule contrast fixture can be regenerated with `python3 -B tools/prepare_capsule_contrasts.py SAMPLER OUTPUT.json` using the [pinned Apple Silicon preparation recipe](Release-Data.md#rebuild-a-pinned-numerical-input). Run the reference diagnosis with `"capsule_contrasts": true` to include these direct calculations for both samples on their published melt bases, or run `palikoi research calibrate` (`case: "acebuches"`) to decompose the 950 °C melt gap across amphibole water budget, FMQ / reduced $\mathrm{Fe}^{3+}$ partitioning, and the remaining `tc_ds62` activity-model residual.

```sh
python3 -B tools/prepare_metabasite_equilibria.py SAMPLER GRID.mtp MANIFEST.json --series 16lzwx2 --controls PROBES.json
python3 -B tools/validate_16lzwx2.py PALIKOI SAMPLER PROBES.json OUT_DIR
```

## Live Green metabasite calculations

`palikoi-metabasite-gibbs/1` accepts a measured whole-rock assay and explicit Fe oxidation and water assumptions. Choose the `green-2016-ds62` library with its SHA-256 from the reference-data inventory. The generated library covers 0.20–1.60 GPa and 620–1020 °C. It uses Green et al. with the MAGEMin 2.1.0 augite and standard-ilmenite selection. A direct comparison at four Acebuches and three 16LZWX2 states gave maximum phase-fraction differences of 0.071 and 0.070 weight percentage points, respectively. This verifies the live solver against the source implementation. The capsule comparisons above provide the independent experimental evidence on reported volume fractions. [Green et al. (2016)](https://doi.org/10.1111/jmg.12211) · [Source and local build recipe](Release-Data.md#rebuild-a-pinned-numerical-input)

## Prepare a grid for another amphibolite assay

Use the same pinned preparation sampler with `--assay`. Provide a JSON object with a unique `id`, `material`, `source`, and `reported_bulk_wt_percent` keyed by `SiO2`, `Al2O3`, `CaO`, `MgO`, `Fe2O3_total`, `K2O`, `Na2O`, and `TiO2`. Supply explicit zeroes for absent modeled oxides. Additional constituents such as `MnO` or `P2O5` remain in the excluded inventory. Provide `conditions` with `h2o_g_per_100g_dry`, `fe3_fraction`, and a `source` for these inputs. Use a `mantlume-metabasite-path/1` template with pressure–temperature knots and a path source appropriate to the selected assay.

```sh
python3 -B tools/prepare_metabasite_equilibria.py SAMPLER LOCAL.mtp LOCAL.json \
  --assay ASSAY.json --path-template PATH.json --experiment-output EXPERIMENT.json
palikoi experiment EXPERIMENT.json RESULT.json
```

The default preparation solves 385 nodes at 0.55–0.65 GPa and 780–950 °C. To sample another pressure–temperature rectangle, set the optional `grid` field in the assay JSON. This example prepares 15 nodes spanning 0.70–0.74 GPa and 760–840 °C.

```json
{
  "grid": {
    "pressure_gpa": {"start": 0.70, "step": 0.02, "count": 3},
    "temperature_c": {"start": 760, "step": 20, "count": 5}
  }
}
```

Each axis has a finite start, positive step and 1–1,024 distinct nodes. Use positive pressure and temperatures above absolute zero. The product of both counts can be at most 4,096, with a 2 MiB table limit. Pressure is in GPa and temperature is in °C. The sampler checks oxide closure at every node.

The experiment carries the axes, assay, preparation engine revision and SHA-256-pinned table. Edition 3 includes the chosen axes in the table bytes and verifies them against the manifest before interpolation. The default fixed grid uses edition 2. Both editions replay offline through the CLI or `run_metabasite_path` in MCP. Compare each new bulk with independent phase, melt-fraction and chemistry measurements. Green et al. calibrated phase boundaries at pressures up to 1.30 GPa. Sampling beyond the calibration is extrapolation. A live Rust metabasite minimizer remains a separate solver milestone. [Activity–composition calibration](https://doi.org/10.1111/jmg.12211)
