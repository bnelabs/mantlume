# Whetstone Lake field comparison

## Specimen G2

G2 (JFW-26) is the aluminosilicate-free, garnet-bearing specimen in Forshaw and Pattison (2023). The selected peak assemblage is garnet, staurolite, muscovite, biotite, plagioclase, quartz and ilmenite. The paper compares both of its bulk estimates at 7.5 kbar (0.75 GPa) and 620 °C. Its local bulk (MADE) was constructed from thin-section modes and representative mineral analyses. For G2 the authors retained all garnet. [Paper, sample selection and Fig. 12](https://doi.org/10.1093/petrology/egad071) · [Sample ID in thesis Table B.2](https://hdl.handle.net/1880/114190)

```sh
palikoi experiment examples/whetstone-g2-xrf.json /tmp/whetstone-g2-xrf-result.json
palikoi experiment examples/whetstone-g2-made.json /tmp/whetstone-g2-made-result.json
```

The requests use the respective G2 XRF and MADE rows from Table 2. Each dry oxide weight is `100 × reported mol% × molar mass / sum(mol% × molar mass)` using Palikoi's molar masses in g/mol. The original iron reports use separate FeO and Fe₂O₃ and imply approximately 0.20 and 0.09 ferric fractions, respectively. Palikoi applies the authors' modeled Fe³⁺/ΣFe of 0.05, preserving the total moles of iron. The authors assumed excess pure H₂O. The replay supplies 4 g H₂O per 100 g of modeled dry oxides and yields free water in both bulks at the comparison point. The 600–640 °C constant-pressure segment is a sensitivity section through that point. Its elapsed coordinates order the computations. [Paper, Table 2 and fluid assumptions](https://doi.org/10.1093/petrology/egad071)

The `v0.2.0-alpha.6` solver completed both five-point replays with zero search-limit flags. It recovered six of the seven reported peak phases at 0.10 wt%. Both runs missed ilmenite. The XRF run predicted 0.31 wt% rutile and the MADE run predicted trace rutile below the presence threshold. The observed staurolite and plagioclase modes are 26 ± 3 vol% and 23 ± 3 vol%. The table records the different measurement bases explicitly. [Paper, results on p. 20](https://ucalgary.ca/sites/default/files/teams/373/23ForshawPattisonWhetstoneLake.pdf#page=20)

| Phase | Observed peak presence | XRF modeled wt% of wet bulk | MADE modeled wt% of wet bulk |
| --- | --- | ---: | ---: |
| Garnet | Yes | 1.12 | 0.55 |
| Staurolite | Yes | 7.86 | 33.84 |
| Muscovite | Yes | 0.84 | 0.21 |
| Biotite | Yes | 26.69 | 29.72 |
| Plagioclase | Yes | 28.95 | 19.81 |
| Quartz | Yes | 31.53 | 13.83 |
| Ilmenite | Yes | 0 | 0 |
| Rutile | No | 0.31 | 0.003 |
| Free H₂O | Model input assumption | 2.70 | 2.05 |

The phase and mass predictions come from `metapelite-gibbs-minimization/v1`, using its MAGEMin 2.1.0 calibration. The authors used Theriak-Domino with some different activity–composition models, including their Fe–Ti phase models. Their locally reconstructed bulk shares data with the thin-section comparison. [Palikoi numerical method](Methods.md#user-supplied-whole-rock-equilibrium)

## Eight-specimen replay

The fixture records final-paper Table 2 XRF and MADE bulks for all eight specimens. It also records the garnet-fractionated FRAC bulks for G6 and M4. The dissertation's Appendix B supplies the specimen and laboratory IDs, raw XRF and titration wt%, georeferencing, point-count and elemental-map modes, and published microprobe summary values. The journal supplementary ZIP was listed by Oxford Academic and its download page returned HTTP 403 during preparation. The accessible dissertation material includes the analytical tables and Appendix B.8's earlier phase diagrams. The replay takes its dry bulk inputs and ferric fractions from the final article, and its reference P–T coordinates from Fig. 12. The plotted coordinates outside G2 are approximate. [Fixture](https://github.com/bnelabs/palikoi/blob/main/tests/fixtures/whetstone-lake-egad071.json) · [Final paper](https://doi.org/10.1093/petrology/egad071) · [Dissertation and Appendix B](https://hdl.handle.net/1880/114190)

```sh
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi-field-build.XXXXXX")
report_dir=$(mktemp -d "${TMPDIR:-/tmp}/palikoi-field-report.XXXXXX")
CARGO_TARGET_DIR="$build_dir" cargo build --release --locked --offline
python3 tools/validate_whetstone_lake.py "$build_dir/release/palikoi" "$report_dir"
```

The report includes each source analysis and uncertainty where tabulated, comparisons by phase and bulk, and exact replay inputs and solver outputs. It uses 0.10 wt% of modeled wet bulk for phase presence. Fluid and melt are recorded with the outputs. The mode distance is half the sum of the absolute differences in solid volume percentage points. Mineral-chemistry comparisons renormalize each reported population and the modeled phase on their shared measured dry oxide basis. All iron in that comparison is expressed as FeO equivalent. Separate garnet zones, feldspar populations and oxide populations retain their reported analytical provenance. [Volume and mass basis](Methods.md#user-supplied-whole-rock-equilibrium)

All 18 bulk runs retained free water at their comparison points and had zero search-limit flags across the replay. The two bulk types gave four exact solid assemblage matches across 16 runs. The MADE bulks lowered the mode distance in all eight specimens, from a median of 19.92 percentage points for XRF to 6.48 for MADE. The local chemistry and modal observations share the same thin-section data. Mineral-chemistry residuals remain in both kinds of run. The published Theriak-Domino quality factors use cations per formula unit and the authors' own uncertainty rules. [Study methods and results](https://doi.org/10.1093/petrology/egad071)

| Specimen | XRF missing / extra solids | MADE missing / extra solids | Mode distance in percentage points, XRF / MADE |
| --- | --- | --- | ---: |
| G2 · JFW-26 | Ilmenite / rutile | Ilmenite / — | 29.75 / 4.56 |
| G6 · JFW-226 | Muscovite / — | Muscovite / — | 13.76 / 5.41 |
| K3 · JFW-59 | — / — | — / garnet | 23.38 / 8.19 |
| K4 · JFW-190 | Muscovite / rutile | Ilmenite, muscovite / — | 16.23 / 7.55 |
| M2 · JFW-68 | — / — | — / — | 10.73 / 2.76 |
| M4 · JFW-11A | — / — | Biotite / — | 16.46 / 4.91 |
| C1 · JFW-32b | Chlorite, muscovite / — | Kyanite, muscovite / garnet, staurolite | 35.42 / 16.18 |
| C3 · JFW-46 | Orthoamphibole / — | Orthoamphibole, staurolite / chlorite | 23.60 / 18.82 |

| Specimen | Observed → XRF / MADE solid vol% | Observed → XRF / MADE dry oxide wt% |
| --- | --- | --- |
| G2 | Staurolite 26.20 ± 3 → 6.19 / 28.80 | Biotite Al₂O₃ 20.48 → 17.34 / 17.43 |
| G6 | Biotite 28.40 → 16.19 / 25.71 | Biotite total Fe as FeO 19.33 → 24.13 / 22.12 |
| K3 | Quartz 14.60 → 37.98 / 16.75 | Titanohematite TiO₂ 9.62 → 12.88 / 17.46 |
| K4 | Plagioclase 24.20 → 33.32 / 25.74 | Biotite SiO₂ 38.12 → 35.51 / 35.33 |
| M2 | Muscovite 37.00 → 29.51 / 35.43 | Titanohematite TiO₂ 11.03 → 17.81 / 16.87 |
| M4 | Muscovite 54.20 → 38.46 / 49.79 | Muscovite Al₂O₃ 38.67 → 38.84 / 38.89 |
| C1 | Cordierite 30.20 → 2.45 / 17.35 | Titanohematite TiO₂ 4.93 → 9.39 / 5.08 |
| C3 | Orthoamphibole 15.60 → 0 / 0 | Cordierite MgO 9.84 → 10.99 / 10.94 |

The M4 peak set includes biotite from the paper's sample description. The Appendix B.5 point count recorded zero biotite mode. The C1 set includes the 3 vol% chlorite in its modal table, also discussed in the paper's assemblage results. The C3 orthoamphibole is outside Palikoi's current phase library. Pyrrhotite reported in C3 lies outside its oxide system. FRAC removes some early garnet in G6 and M4. The FRAC versus full-section mode distances are 11.14 and 11.85 percentage points. The corresponding comparison for the reacting volume would require its own normalized observed modes. Use `palikoi research calibrate` (`"case": "whetstone"`) to attribute G2's XRF–MADE staurolite shift (`~6.2 -> 28.8 vol%`, vs `4.98 vol%` in the coupled XRF transect baseline and `26.20 ± 3 vol%` observed) across `MnNCKFMASHT` (`MnO`), garnet-core fractionation, `H2O`, `fe3_fraction`, archived `v1`/`v2` solvers, unmodeled `ZnO`, and remaining ilmenite/rutile mismatch. [Paper selection, fractionation and results](https://doi.org/10.1093/petrology/egad071)
