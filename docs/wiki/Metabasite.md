# Acebuches amphibolite equilibrium

Open **Simulation → Compare scenarios → Acebuches amphibolite equilibrium**. Edit the pressure and temperature knots to sample the bundled fixed-composition grid. The JSON records weight and volume fractions, phase chemistry, component masses and the pressure–temperature points that support each evaluation. The same path runs in the CLI and MCP. [TelluDeck 0.3.0 downloads](https://github.com/bnelabs/mantlume/releases/tag/v0.3.0)

```sh
telludeck experiment examples/acebuches-metabasite-path.json /tmp/acebuches-result.json
```

## Starting composition and calibration

The Acebuches amphibolite comes from the Aracena metamorphic belt in Spain. Its initial modal measurements are 49 vol% hornblende, 46 vol% plagioclase and 5 vol% ilmenite. The Table 1 footnote expresses total whole-rock iron as Fe₂O₃. Preparation converts its iron moles to the FeO plus excess-oxygen model basis. The reported 0.22 wt% MnO is outside the ten-component `mb` system and remains in the assay's excluded inventory. Bulk water and Fe³⁺/ΣFe were unreported. The reference grid uses 0.65 g H₂O per 100 g modeled dry oxides, guided by the small amount of melt at 850 °C, and an assumed 0.10 ferric fraction. [Primary experiments and assay](https://doi.org/10.2138/am-2001-11-1208) · [Source table, composition and experiment fixture](https://github.com/bnelabs/mantlume/blob/main/tests/fixtures/acebuches-lopez-castro.json)

The `acebuches-fixed-bulk-magemin-grid/v1` calculation uses 385 equilibria between 0.55 and 0.65 GPa at 0.01 GPa spacing and 780–950 °C at 5 °C spacing. MAGEMin 2.1.0 `mb` applies the Green et al. activity–composition models and Holland–Powell `tc_ds62` data. This grid selects the augitic clinopyroxene and standard ilmenite models. Each phase stores its component masses and volume per kg of modeled bulk, computed from the reference density. The reader interpolates extensive phase values only within a shared assemblage and computes volume and chemistry by renormalizing the interpolated phase inventories. If the corners disagree, the result records their assemblages and weights as separate candidate states. [Green et al. (2016)](https://doi.org/10.1111/jmg.12211) · [MAGEMin method](https://doi.org/10.1029/2022GC010427) · [Pinned model and table digest](https://github.com/bnelabs/mantlume/blob/main/assets/acebuches-metabasite.json)

## Capsule comparisons at 0.60 GPa

The four waypoints sample separate experimental capsules. The displayed elapsed values order the comparison. All published target phases are recovered at 850 and 900 °C, and the 800 °C state is melt-free at the 0.10 wt% threshold. The augitic clinopyroxene prediction at 800 °C is earlier than the experiment. The data place the first observed melt between 800 and 850 °C, with incremental heating estimating 826 °C. The packaged comparison retains the 950 °C run to show the size of the disagreement at higher melt fraction. [Table 1, Figures 2 and 4](https://doi.org/10.2138/am-2001-11-1208)

| Capsule | Temperature | Observed melt | Modeled melt | Observed versus modeled clinopyroxene |
| --- | ---: | ---: | ---: | --- |
| SL-84 | 800 °C | 0 vol% | 0.00 vol% | Absent versus 14.26 vol% |
| SL-1 | 850 °C | ≈2 vol% | 1.54 vol% | About 5 versus 16.15 vol% |
| SL-18 | 900 °C | ≈4 vol% | 5.55 vol% | Present, modeled 18.81 vol% |
| SL-31 | 950 °C | 32 vol% | 14.10 vol% | About 11 versus 20.68 vol% |

Composition residuals use each phase's common measured dry oxides and total phase iron as FeO. At 850 °C, modeled clinopyroxene differs by −0.07 weight percentage points in CaO and +0.42 in MgO. At 900 °C these differences are +1.58 and −1.09 points. The calcic amphibole is systematically more aluminous. Its normalized Al₂O₃ differences are +4.99 points at 850 °C and +6.20 at 900 °C. Amphibole modes are low and clinopyroxene modes are high. The supported interpretation is limited to the presence of the phases and the scale of low-degree melting near the 850 and 900 °C experiments. First clinopyroxene appearance, precise amphibole chemistry and higher melt fractions remain unresolved. [Phase analyses and modal trends](https://doi.org/10.2138/am-2001-11-1208) · [Released comparison JSON](https://github.com/bnelabs/mantlume/releases/tag/v0.3.0)

## Numerical replay

Direct MAGEMin calculations at all 340 cell centers matched the grid's assemblages wherever interpolation resolved one. The ten cells flagged as phase boundaries included a corner matching the direct phase set at the 0.10 wt% threshold. The maximum resolved differences were 0.0106 percentage points for phase weight and volume. These checks verify the grid interpolation between its reference equilibria. The capsule comparisons constrain the experimental interpretation for this specific composition and pressure. [Preparation and verification files](https://github.com/bnelabs/mantlume/tree/main/tools)

Build `tools/sample_metabasite_equilibria.c` using headers from the pinned MAGEMin source revision and link to its v2.1.0 dynamic library. The Apple Silicon verification used the upstream MAGEMin JLL and its pinned NLopt 2.8.0 in a temporary preparation directory. Run `tools/prepare_metabasite_equilibria.py` with the sampler executable, output `.mtp`, manifest path and `--controls` report path. The tool checks the reconstructed bulk at each node. The distributed Rust workbench reads the precomputed values with no additional runtime. [MAGEMin v2.1.0](https://github.com/ComputationalThermodynamics/MAGEMin/releases/tag/v2.1.0) · [Reproduction tool](https://github.com/bnelabs/mantlume/blob/main/tools/prepare_metabasite_equilibria.py)
