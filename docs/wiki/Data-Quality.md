# Geoscience data quality

`palikoi qa check INPUT [PACK...]` audits an ingest pack, an atlas pack, a saved project, a normalized table or a delimited source table. Pass survey packs to include source-specific map comparisons. Without explicit paths, the CLI uses registered atlas packs. Audit a verified ingest pack to keep the same mapping for quality screening and modeling.

```sh
palikoi qa check assay-pack /path/to/survey --out quality.json --plots quality-figures
```

The `palikoi-data-quality/1` report retains source pins, the algorithm, structured findings, affected source rows, thresholds and suggested checks. The score is the percentage of records with neither a warning nor a blocker. A score can be computed only when the input contains records. Read the findings and completeness summaries alongside the score.

## Checks and interpretation

- **Mass closure.** Compare a reported analytical total or a sufficiently complete major-oxide suite with 98–102 wt%. Totals below 95 wt% or above 105 wt% are blockers. The inferred suite uses one iron basis and avoids adding reported volatile species a second time when LOI is used. LOI versus H₂O and CO₂ is a consistency screen.
- **Charge balance.** Charge from supported measured ions is evaluated on a common concentration basis. The warning threshold is an absolute error above 5%. The blocker threshold is above 10%. Audit missing major ions and check the molality or volumetric basis.
- **Censoring and provenance.** Preserve observed, missing, censored and invalid cells and report their counts per analyte. Check sample identity, uncertainties and source metadata before quantitative interpretation.
- **Trace elements.** Compute Ce and Eu anomalies relative to the geometric mean of neighboring CI-normalized abundances when all required parts were measured. Interpret the anomaly in its analytical and geological context. [McDonough and Sun (1995)](https://doi.org/10.1016/0009-2541(94)00140-4)
- **Replicates.** Compute relative percent difference for exact duplicate pairs with comparable units. With at least 12 pairs, estimate concentration-dependent precision from median absolute pair differences in three concentration bins. The plot and report retain analyte, concentration and unit. [Thompson and Howarth (1978)](https://doi.org/10.1016/0375-6742(78)90035-3)
- **Compositional screening.** Use log ratios of comparable mass fractions and retain the screened parts. Below-limit values with a numeric bound contribute half that bound, rescaled by multiplicative replacement within the selected subcomposition. Reject rows with unknown limits and incomplete parts from this calculation. Fit robust covariance in ILR space and report squared Mahalanobis distances against a 97.5% χ² cutoff. Report separate marginal IQR and modified Z-score checks. [Martín-Fernández et al. (2003)](https://doi.org/10.1023/A:1023866030544)
- **Positions and cores.** Screen invalid and reversed coordinate axes, `(0, 0)`, locations within 10 m, and samples aligned to 0.1° or 0.01° grids. Compare recognized lithologic descriptions against containing survey units and include the map edition, digest and scale. Audit interval order, overlap and age reversals within borehole groups.

## Diagnostic figures

The SVG export writes closure and charge-balance histograms, a missingness and censoring heatmap, CLR PCA and Mahalanobis Q–Q panels, a bivariate figure, and a spatial integrity plot. The bivariate figure includes Harker, total alkali versus silica and duplicate-precision panels when the input supplies the required fields. Censored quantities are plotted at their recorded bounds. A total-alkali bound combines measurements and bounds with compatible directions. The TAS panel uses the reported mass fractions for screening. Report output pins individual SVGs by SHA-256 when a plot directory was requested. The completeness plot displays a bounded subset of large tables and the JSON includes the full matrix.

On macOS open the command palette with **⌘K** and choose **Audit data quality**. The dashboard shows the score, severity counts, five diagnostics and a sample map. Select a plotted sample or expand a finding and choose its source row to highlight the location. A finding can identify a source row whose coordinates are missing or invalid. The **Import data** command can reopen an exported quality report in the dashboard.

The read-only MCP tool `audit_data_quality` takes `path`, optional `pack_paths` and optional `include_plots` for inline SVGs. [Ingest formats and provenance](Data-Ingestion.md)
