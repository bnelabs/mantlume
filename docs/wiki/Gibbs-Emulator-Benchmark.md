# GEOROC Gibbs emulator benchmark

The final dry whole-rock holdout covered **43 of 44 specimens at nominal 90% coverage**. A specimen counted as covered when the interval contained the exact Palikoi phase fractions for every phase at all three sampled pressure–temperature states. Its calibrated half-width was **20.07 weight percentage points**. This is a screening benchmark for the exact solver. The labels are calculated equilibria on measured assays, with dry conditions and Fe³⁺/total Fe = 0.10 prescribed. They provide no direct observation of the modal mineralogy at the sampled conditions. [Benchmark and digest manifest](../../tests/fixtures/georoc-emulator-benchmark.json) · [GEOROC part 1](https://doi.org/10.25625/RZZ9VM/TYTZNE) · [GEOROC part 2](https://doi.org/10.25625/RZZ9VM/HHXLII)

## Results

| Control | Empirical coverage at nominal 90% | Interval half-width in wt percentage points | Phase presence agreement | Modal RMSE in wt percentage points |
| --- | ---: | ---: | ---: | ---: |
| Initial source-matched specimen split | 21/24 (87.5%) | 16.60 | 96.28% | 2.13 |
| Refitted model on a broader first holdout | 30/40 (75.0%) | 17.44 | 95.57% | 2.32 |
| Frozen refit with intervals recalibrated on the broader population | **43/44 (97.7%)** | **20.07** | **94.62%** | **1.99** |

The first two controls failed deployment eligibility. A separate exploratory run using nominal 95% intervals before the dry-phase eligibility correction covered 23/24 specimens. The final row uses the ordinary nominal 90% split-conformal order statistic, rank 70 of 76. The separately reported upper tolerance bound at 95% content confidence uses rank 73, gives the same 43/44 coverage and widens the half-width to 21.86 percentage points. The confidence calculation assumes the specimen residuals are exchangeable. The holdout and its source definition bound the coverage claim.

The final row has 132 exact labels spanning 0.13–0.45 GPa and 1040–1210 °C. Phase presence uses a 0.1 wt% threshold over all phase decisions. Nine cases within the sampling design exceeded the runtime's empirical composition or distance bounds. Accuracy is evaluated on all holdout rows, including those nine cases. A change in water content, ferric fraction, rock type or thermal range requires new evidence. [Exact Holland calibration scope](Igneous-Petrology.md)

In separately launched, network-denied CLI processes, the median for the same 132 queries was **38.19 ms with the emulator request and 504.76 ms with exact Gibbs**, a **13.2×** speedup. The emulator served 123 cases at a maximum allowed half-width of 0.30 and routed nine to exact Gibbs. The served-case modal RMSE was 1.96 weight percentage points. Its maximum oxide residual was **5.56 × 10⁻¹⁶ kg/kg**. Exact fallback handled all eight additional pressure, temperature and composition challenges. Tightening the tolerance to 0.10 on an otherwise eligible query also triggered fallback. [Runtime results and input pins](../../tests/fixtures/georoc-emulator-benchmark.json)

## Reproduction

Verify the two GEOROC tables and prepare the `holland-2018-ds634` library. Use the `exact_template` object from the manifest as `TEMPLATE.json`. The script fills each exact request's composition, source record, and pressure and temperature. The measured runtime used an optimized macOS arm64 Palikoi build and the same verified calibration for both routes. [Prepare local reference data](Release-Data.md#rebuild-a-pinned-numerical-input)

```sh
python3 -B tools/prepare_georoc_surrogate_design.py PART1.csv PART2.csv REFIT.json --cohort refit
python3 -B tools/prepare_georoc_surrogate_design.py PART1.csv PART2.csv SUPPLEMENTAL.json --cohort supplemental
python3 -B tools/prepare_emulator_sweep.py PALIKOI TEMPLATE.json REFIT.json FIT_DATA.json \
  --calibration-file igneous-live-gibbs.json --weights FIT_WEIGHTS.json --benchmark FIT_REPORT.json \
  --epochs 200 --hidden 32 --phase-mode-loss 0.10
python3 -B tools/prepare_emulator_sweep.py PALIKOI TEMPLATE.json SUPPLEMENTAL.json SUPPLEMENTAL_DATA.json \
  --calibration-file igneous-live-gibbs.json
python3 -B tools/calibrate_georoc_emulator.py FIT_DATA.json FIT_WEIGHTS.json SUPPLEMENTAL_DATA.json NEW_OUTPUT
```

The refit trains on 77 specimens. Its held-out 40 then contribute to the recalibration along with 36 new specimens. The final 44 have disjoint publisher IDs and sample names and were reserved before the recalibration. The manifest records the split identities, exact binary and library SHA-256, dataset pins, and weight hashes. The train, calibration and test labels stay in their recorded splits. [Coverage calculation](https://arxiv.org/abs/2107.07511)

## Hydrous and redox `palikoi-emulator-weights/2` extension

`src/emulator.rs`, `tools/prepare_emulator_sweep.py`, and `tools/calibrate_georoc_emulator.py` preserve `palikoi-emulator-weights/1` byte-for-byte while adding `palikoi-emulator-weights/2` (`--format v2`) with multi-layer ReLU networks, Latin-hypercube `H2O` (`h2o_wt_percent`) and `Fe3+/Fe_tot` (`fe3_fraction` -> excess `O`) axes, dry-oxide fingerprint checks preventing specimen leakage across hydration states, regularized full-covariance Mahalanobis distance (`precision_matrix`, `maximum_mahalanobis`), and convex-hull separating halfspaces (`hull_normals`, `hull_offsets`). Any hypercube, hydrous/redox range, full Mahalanobis, or convex-hull facet violation routes strictly to exact Gibbs minimization (`evaluator = "exact-fallback"`, `reason = "out-of-domain"`). Both Rust (`v2_hydrous_redox_emulator_enforces_mahalanobis_and_hull_ood_and_tight_conformal_band`) and Python (`EmulatorV2CalibrationTest`, achieving `>= 90%` specimen-disjoint coverage and `< 8 wt%` half-width on synthetic hydrous/redox data) tests verify this contract offline.
