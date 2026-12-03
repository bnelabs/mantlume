# Hydrogeology, Kinetic Transport & Paleomagnetism

Palikoi's Round 3 Sprint 22 adds three pure-Rust scientific engines spanning quantitative hydrogeology, geochemical reactive transport, and tectonic paleomagnetism, each exposed identically via CLI, MCP (`readOnlyHint: true`), native macOS `chart_view` interactive charts, and `palikoi-paper` vector SVG / 300 DPI PNG export.

- [Scientific methods](Methods.md#charge-balance-and-transport) · [Agent integration](Agent-Integration.md) · [Plate reconstruction](Plate-Reconstruction.md)

---

## 1. 2D Groundwater Flow & Streamlines (`palikoi aqueous flow-2d`)

MCP tool: `simulate_groundwater_2d` · Receipt format: `palikoi-groundwater-flow-2d/1`

Solves heterogeneous 2D confined and unconfined (Dupuit–Forchheimer, damped Picard outer loop) steady-state and transient groundwater flow on a structured grid (`nx × ny <= 4096`) with harmonic inter-cell transmissivities and a Jacobi-preconditioned Conjugate Gradient (PCG) linear solver:

$$\nabla \cdot \left(T(\mathbf{x}, h) \nabla h\right) + R + \sum_w Q_w \delta(\mathbf{x} - \mathbf{x}_w) + \sum_r C_r (h_r - h)\delta(\mathbf{x} - \mathbf{x}_r) = S \frac{\partial h}{\partial t}$$

- **Boundary conditions**: Independent `west`, `east`, `south`, and `north` faces accepting `dirichlet` (`head_m`), `neumann` (`flux_m2_s`), or `cauchy` (`head_m`, `conductance_m_s`).
- **Time integration**: `backward-euler` ($\theta = 1.0$) or `crank-nicolson` ($\theta = 0.5$) with optional geometric step growth (`dt_growth`) for early-time cone-of-depression resolution.
- **Analytical controls**: Computes the pure-Rust exponential integral $W(u) = E_1(u)$ directly for single pumping-well transient confined tests. Away from the discrete wellbore cell ($\ge 5\Delta x$), numerical drawdown reproduces the analytical Theis (1935) solution within $< 1.0\%$ and linear/Dupuit steady controls within `< 1e-10` m and `< 2e-3` m respectively.
- **Streamlines & capture zones**: Bilinearly interpolated staggered pore-water velocities integrated with `rk4` or `rk2` (`forward`, `backward`, or automatic well ring `capture_zone_particles_per_well`), rendered directly to `flow2d_svg` with marching-squares equipotential contours.

---

## 2. Kinetic & High-Ionic-Strength Reactive Transport (`palikoi aqueous kinetic-transport`)

MCP tool: `run_kinetic_reactive_transport` · Receipt format: `palikoi-reactive-transport-kinetic/1`

Preserves the archived `reactive-transport-1d-adr/v1` contract untouched while adding Strang-split multi-species reactive transport for `Na`, `Ca`, `Mg`, `Cl`, `SO4`, `C`, `Si`, and conserved alkalinity:

- **TST mineral kinetics**: Transition-State-Theory rate law (`calcite`, `dolomite`, `gypsum`, `quartz`) with acid, neutral, and carbonate mechanisms (`Palandri & Kharaka 2004`) and PHREEQC `phreeqc.dat` analytical $\log_{10} K(T)$.
- **Cation exchange (`Na–Ca–Mg`)**: Both **Gaines–Thomas** (equivalent fraction) and **Vanselow** (mole fraction) conventions coupled strictly to aqueous speciation and total bulk inventory (`closure_residual_mol_m2 < 1e-10`). Reproduces PHREEQC Example 11 chromatographic fronts (`Na+` early elution, `Mg2+` snowplow enrichment peak, and retarded `Ca2+` breakthrough).
- **Activity model comparison**: Evaluates **Davies**, **Extended Debye–Hückel (Truesdell–Jones)**, and **Pitzer** (with PHREEQC `pitzer.dat` carbonate virial pairs via `src/aqueous/brine.rs`) side-by-side on both the inlet solution and the final outlet cell (`activity_model_comparison`), plus embedded `transport_svg`. [PHREEQC kinetic/exchange fixture](../../tests/fixtures/aqueous-kinetic-exchange-phreeqc.json)

---

## 3. Core Paleomagnetism (`palikoi paleomag demag` & `palikoi paleomag directions`)

### Demagnetization & Kirschvink PCA (`analyze_paleomag_demag`, `palikoi-paleomag-demag/1`)

- Evaluates thermal (`temperature_c`), alternating-field (`af_mt`), or vector (`ned`) demagnetization steps.
- Computes unanchored and origin-anchored Kirschvink (1980) Principal Component Analysis with exact symmetric $3 \times 3$ Jacobi eigenvectors, Maximum Angular Deviation ($\mathrm{MAD} = \arctan\sqrt{(\lambda_2 + \lambda_3)/\lambda_1}$), Deviation Angle ($\mathrm{DANG}$), and Zijderveld orthogonal projections (`zijderveld_svg`).

### Directional Statistics, Fold/Reversal Tests & APWP Overlay (`analyze_paleomag_directions`, `palikoi-paleomag-directions/1`)

- **Fisher (1953)** mean declination/inclination, resultant $R$, precision $k$, $\alpha_{95}$, and $\mathrm{ASD}_{63}$ in both geographic and right-hand-rule tilt-corrected stratigraphic coordinates.
- **Fold test**: Evaluates both **McElhinny (1964)** precision ratio $k_s/k_g$ against exact $F_{2(N-1),2(N-1),0.95}$ (regularized incomplete beta) and **Tauxe & Watson (1994)** nonparametric bootstrap unfolding (`-20%` to `120%`, deterministic `SplitMix64` resampling), classifying `"pre-folding"`, `"syn-folding"`, `"post-folding"`, or `"indeterminate"` with `fold_test_svg`.
- **Reversal test**: **McFadden & McElhinny (1990)** angular distance $\gamma_{\mathrm{obs}}$ vs. $\gamma_c$ classifying `A`, `B`, `C`, `indeterminate`, or `negative`.
- **VGP, paleolatitude & EarthByte 3.0 overlay**: Computes dipole paleolatitude $\lambda = \arctan(\frac{1}{2}\tan I)$, VGP coordinates, $(d_p, d_m)$ ovals, and overlays against either installed **EarthByte 3.0** plate reconstructions (`plate_model` / `compare_plate_model: true`) or explicit `reference_apwp` / `reference_paleolatitudes` tables, quantifying paleolatitude residual, tectonic rotation $R = D_{\mathrm{obs}} - D_{\mathrm{pred}}$, and inclination flattening $F = I_{\mathrm{pred}} - I_{\mathrm{obs}}$ (`paleolatitude_svg`).

### Honest Scope Limits

- `flow2d` assumes isotropic cell hydraulic conductivity ($K_x = K_y = K$) per grid cell; aquifer anisotropy and 3D multi-layer leakage are not yet represented in `palikoi-groundwater-flow-2d/1`.
- `kinetic_transport` evaluates Pitzer virial pairs using 25 °C PHREEQC `pitzer.dat` coefficients; high-temperature ($> 40\ ^\circ\mathrm{C}$) Pitzer brine extrapolations remain approximate.
- Paleomagnetic VGP/paleolatitude assumes a geocentric axial dipole (GAD) field and notes any missing EarthByte rotation paths explicitly without hidden interpolation.
