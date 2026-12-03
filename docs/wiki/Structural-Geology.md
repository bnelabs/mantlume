# Structural geology, stereonets, paleostress and balanced sections

Palikoi's pure-Rust structural geology engine (`src/structural.rs` and `src/cross_section/restore.rs`) evaluates spherical orientation statistics, Angelier/Bott fault-slip paleostress tensors, 3D fault slip and dilation tendencies on installed fault layers, and balanced 2D cross-section restoration.

## Stereonets and spherical fabric statistics

Use `palikoi structural fabric INPUT.json [RESULT.json]` (`analyze_structural_fabric`, `palikoi-structural-fabric/1`):

- **Projections & primitives**: Schmidt equal-area and Wulff equal-angle lower- or upper-hemisphere projections for right-hand-rule planes (`strike_deg`, `dip_deg`), linear features (`trend_deg`, `plunge_deg`), great-circle arcs, and small circles (`axis_trend_deg`, `axis_plunge_deg`, `half_angle_deg`).
- **Orientation tensor & fold geometry**: Cyclic Jacobi eigensolver on the orientation tensor yielding eigenvalues $\lambda_1 \ge \lambda_2 \ge \lambda_3$, cylindrical fold $\beta$-axis eigenvector ($e_3$), $\pi$-girdle best-fit great circle, Woodcock shape/strength indices ($K, C$), and Vollmer $P/G/R$ classification (`point`, `girdle`, `random`).
- **Spherical dispersion & contouring**: Fisher mean orientation, resultant length $R$, precision parameter $k$, cone of 95% confidence ($\alpha_{95}$), and Kamb counting-circle density grid ($\sigma$ deviations).
- **Publication & native UI**: Each receipt embeds `stereonet_svg` (rendered into vector PDF and 300 DPI PNG by `palikoi-paper`) and opens directly in macOS native AppKit (`Stereonet & structural fabric` in the command palette or by opening a saved receipt).

## Paleostress inversion and 3D fault stress

Use `palikoi structural paleostress INPUT.json [RESULT.json]` (`invert_paleostress`, `palikoi-paleostress/1`):

- **Angelier / Bott reduced stress-tensor inversion**: Accepts fault-slip populations (`strike_deg`, `dip_deg`, `rake_deg` in Aki–Richards convention), initializes via the Angelier/Michael 5-component linear nullspace + Fibonacci SO(3) scan, and refines $(\sigma_1, \sigma_2, \sigma_3)$ orientations and shape ratio $\Phi = (\sigma_2 - \sigma_3)/(\sigma_1 - \sigma_3)$ to minimize angular slip misfit.
- **Multi-phase separation**: Set `max_phases > 1` and `misfit_threshold_deg` to peel coherent subsets iteratively and invert superimposed deformational phases separately.
- **3D stress on mapped or explicit faults**: Supply `stress_evaluation` with principal stress magnitudes (`sigma1_mpa`, `sigma2_mpa`, `sigma3_mpa`), `pore_fluid_factor` $\lambda$ (or `pore_pressure_mpa`), and explicit or digest-pinned `mapped_trace` fault segments to compute normal stress $\sigma_n$, effective normal stress $\sigma_n'$, shear stress $\tau$, slip tendency $T_s = \tau / \sigma_n'$, dilation tendency $T_d = (\sigma_1 - \sigma_n)/(\sigma_1 - \sigma_3)$, and a 3D Mohr construction (`mohr_svg`).

## 2D cross-section restoration and balancing

Use `palikoi section restore INPUT.json [RESULT.json]` (`restore_cross_section`, `palikoi-section-restoration/1`):

- **Bed-length & area-depth balancing**: Computes segment arc lengths $L_0$, deformed end-to-end spans $L_d$, bed-length shortening $S = L_0 - L_d$, pin-line unfolded segments, loose-line spread, and signed excess areas $A_h$ above `regional_depth_m`.
- **Epard–Groshong (1993) depth to detachment**: Regresses $A_h$ against $-z_{\text{reg},h}$ across horizons to solve area-depth shortening and detachment depth (`detachment_depth_m`).
- **Geometric impossibility flags**: Explicitly checks `bed-length-inconsistency`, `negative-excess-area`, `overhanging-loose-line`, `stratigraphic-inversion-or-crossing`, and `area-depth-detachment-mismatch`, and plugs directly into `palikoi section assemble`. [Frontier methods](Frontier-Methods.md#geological-transects-and-physics)
