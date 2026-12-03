# Seismology, Regularized Geophysical Inversion & Geodesy

Palikoi extends forward-only gravity, thermal, and elastic dislocation calculations with binary waveform extraction, moment-tensor & crustal seismology (`src/seismology.rs`), Tikhonov-regularized potential & thermal inversions (`src/geophysics_inv.rs`), and GNSS velocity-gradient strain & bounded Okada slip inversion (`src/tectonics/geodesy.rs`).

## Waveform Extraction (`palikoi-ingest miniseed | sac | segy`)

`tools/palikoi-ingest/src/seismic.rs` normalizes binary geophysical traces with SHA-256 provenance (`palikoi-external-data-extract/1`) via `palikoi ingest extract` and MCP `extract_external_data`:

- **MiniSEED (`miniseed FILE LIMIT`)**: SEED 2.4 fixed headers, Blockette 1000 byte-order/record-length decoding, encodings `1` (`int16`), `3` (`int32`), `4` (`ieee-float32`), `5` (`ieee-float64`), `10` (`steim1`), and `11` (`steim2`).
- **SAC (`sac FILE LIMIT`)**: Auto-endianness via `NVHDR == 6`, `-12345` sentinel -> `null` normalization, station/event coordinates, and bounded sample arrays.
- **SEG-Y (`segy FILE TRACE_LIMIT SAMPLE_LIMIT`)**: EBCDIC (IBM037) / ASCII 3200-byte textual reel headers, rev 0/1 binary headers, and formats `1` (exact IBM 32-bit hex float), `2` (`i32`), `3` (`i16`), `5` (`f32`), and `8` (`i8`).

## Core Seismology (`palikoi seismology ...`)

- **Frequency–magnitude & completeness (`palikoi seismology catalog`, `analyze_seismic_catalog`)**: Wiemer & Wyss (2000) MaxC and GFT completeness $M_c$, Aki (1965) MLE $b$-value, Shi & Bolt (1982) uncertainty, seeded `SplitMix64` bootstrap 95% confidence bounds, and `fmd_svg`.
- **Moment tensor decomposition (`palikoi seismology moment-tensor`, `decompose_moment_tensor`)**: Converts Harvard/GCMT USE or NED tensors, computes exact eigenvalues and $T/B/P$ axes via $3\times 3$ cyclic Jacobi, Silver–Jordan $M_0$ & Kanamori $M_w$, Vavryčuk (2015) ISO / CLVD / DC percentages, both Aki–Richards nodal planes, and equal-area lower-hemisphere `beachball_svg`.
- **1D crustal arrivals, Wadati & receiver-function $H$–$\kappa$ (`palikoi seismology crustal`, `analyze_crustal_seismology`)**: Direct diving ray parameter bisection plus critically refracted head waves (`Pg`/`Pn`/`P*`), Wadati $V_p/V_s$ & Poisson ratio regression, and Zhu & Kanamori (2000) $H$–$\kappa$ stacking with curvature uncertainties and `hk_svg`.

## Regularized 2D Geophysical & Thermal Inversion

- **Gravity & magnetics (`palikoi section invert-potential`, `invert_potential_field`)**: Li & Oldenburg (1996) depth-weighted smoothness + IRLS compactness box-constrained Tikhonov inversion over 2D/2.5D rectangular section grids using `cross_section::polygon_gravity` and analytical 2D prism magnetic susceptibility kernels with automatic L-curve maximum-curvature selection.
- **Heterogeneous 2D thermal $k$/$A$ inversion (`palikoi section invert-thermal`, `invert_section_thermal`)**: Damped Gauss–Newton inversion across mapped lithological units with strict separation between `"role": "fit"` training stations and `"role": "holdout"` stations. On the `"balfour-cross-validation"` benchmark, the uniform 1-parameter basal offset baseline fits Balfour (`R24-005025`, $36.3\ \mathrm{mW/m^2}$) while missing the $56.0\ \mathrm{mW/m^2}$ basement station by $19.7\ \mathrm{mW/m^2}$, whereas two-unit ($k_u, A_u$) heterogeneous inversion trained cleanly on fit stations reduces held-out error below $2\ \mathrm{mW/m^2}$ without masking remaining misfits.

## Geodesy Strain & Okada Slip (`palikoi tectonics strain | invert-slip`)

- **GNSS velocity-gradient strain (`palikoi tectonics strain`, `analyze_gnss_strain`)**: Pure-Rust Bowyer–Watson 2D Delaunay triangulation plus distance-weighted Shen et al. (1996) regularized strain tensors (`dilatation_per_yr`, `max_shear_per_yr`, `rotation_rad_per_yr`, `e1_per_yr`, `e2_per_yr`, `e1_azimuth_deg`, `strain_svg`).
- **Bounded Okada slip inversion (`palikoi tectonics invert-slip`, `invert_okada_slip`)**: Weighted damped projected Gauss–Seidel box-constrained inversion of strike-slip, dip-slip, and optional opening over rectangular fault patches (including pinned `mapped_fault` strike lookup), reporting scalar moment, equivalent $M_w$, reduced $\chi^2$, and `slip_svg`. [Geophysics and tectonics](Geophysics-and-Tectonics.md) · [Frontier methods](Frontier-Methods.md) · [Agent integration](Agent-Integration.md)
