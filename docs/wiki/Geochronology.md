# Geochronology

Age and isotope receipts retain the original measurements, algorithm edition and SHA-256 of the canonical request. Pack-based requests identify the edition and layer digests. A Study analysis reopens each observation against its installed pack before recalculating. Import a saved comparison or Lu–Hf result in macOS to review its chart. [Dated Study observations](Study-Workspace.md#dated-observations)

## Weighted ages and provenance

`palikoi geochron summary PACK LAYER [FILTER.json]` accepts an extracted dated point pack. The filter supports sample, method, material and age range. `palikoi geochron weighted INPUT.json` accepts explicit measurements. Choose comparable ages before interpreting a pooled mean.

Weights are inverse analytical 1σ variance, with 1σ equal to half the reported 2σ value. The upper chi-square tail uses n − 1 degrees of freedom. The expanded 2σ error multiplies the internal error by √max(1, MSWD). The receipt retains records with missing or zero uncertainty and records their exclusion. Optional rules flag iterative leave-one-out 2σ discrepancies or points beyond six median absolute deviations, provided the latter is nonzero.

`palikoi geochron compare INPUT.json RESULT.json` calculates adaptive Gaussian KDEs, analytical-error PDPs, empirical KS and Kuiper distances, and Wasserstein-1 distance in Ma. The KS p-value is asymptotic for a continuous null. Likeness integrates the smaller of two normalized KDEs. Similarity integrates their geometric mean. MDS embeds empirical Wasserstein distances. The density plot displays the ICS period and epoch bands covered by the age grid. [Timescale sources](Geological-Timescale.md)

## U–Pb concordia

`palikoi geochron concordia INPUT.json RESULT.json` samples Wetherill or Tera–Wasserburg coordinates and optionally fits York regression with per-analysis correlation. Input x and y errors are 1σ. The decay constants are λ₂₃₈ = 1.55125 × 10⁻¹⁰ yr⁻¹ and λ₂₃₅ = 9.8485 × 10⁻¹⁰ yr⁻¹. The ²³⁸U/²³⁵U reference is 137.818. Intercept errors propagate the line covariance. [Jaffey et al.](https://doi.org/10.1103/PhysRevC.4.1889) · [Hiess et al.](https://doi.org/10.1126/science.1215507) · [York et al.](https://doi.org/10.1119/1.1632486)

## Lu–Hf evolution

`palikoi geochron luhf INPUT.json RESULT.json` or a CSV input uses individual measured ¹⁷⁶Hf/¹⁷⁷Hf, ¹⁷⁶Lu/¹⁷⁷Hf and a crystallization age. `palikoi geochron luhf-pack PACK LAYER RESULT.json` uses original Geoscience Australia Lu–Hf spot records. The publisher layer also includes analyses with missing Hf ratios or age. Select a response with the normalized Hf age and both isotope ratios. The calculation retains each available uncertainty basis. [Publisher service](https://www.ga.gov.au/scientific-topics/disciplines/geochronology)

Initial Hf is the present ratio minus present Lu/Hf × expm1(λt). Epsilon is 10,000 × (initial Hf divided by CHUR at t − 1). λ is 1.867 × 10⁻¹¹ yr⁻¹, CHUR ratios are 0.282785 and 0.0336, and mantle ratios are 0.28325 and 0.0384. The default crustal Lu/Hf is 0.015. Model ages are intersections with these reservoirs. Linear uncertainty propagation uses the reported errors and supplied correlations. Unreported correlations use zero. Missing required uncertainties and invalid age intersections yield null values. [Söderlund et al.](https://doi.org/10.1016/S0012-821X(04)00012-3) · [Bouvier et al.](https://doi.org/10.1016/j.epsl.2008.06.010) · [Griffin et al.](https://doi.org/10.1016/S0016-7037(99)00343-9)

Editable input examples appear in the [MCP documentation](Agent-Integration.md) and the repository's examples. `palikoi geochron replay RESULT.json` verifies the embedded request and numerical result.
