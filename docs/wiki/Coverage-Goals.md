# Coverage goals

Earth is the priority for regional formations, subsurface data and geochemistry. Moon and Mars use the same pack contract so global geological geometry, regional survey products and every quantitative layer can retain its own scale, coverage and provenance. Every linked goal has an acceptance test and lives in its release milestone.

The first lunar regional pack covers Apollo 15 with a 1:50,000 map, a 5 m terrain strip and two sample points. The first Martian regional pack covers parts of Gale’s lower Peace Vallis fan and Bradbury Rise with mapped unit traces, a 1 m elevation window and three APXS analyses. Source GIS for the published Gale map and the geodetic offsets of the APXS spots remain open. Finer polar and regional coverage, other traverse sites and orbital data remain tracked below. [Planetary products and coverage](Planetary-Projects.md)

Survey packs now cover Australia at 1:1 million, the Republic of Ireland at 1:100,000, Great Britain and included Northern Ireland areas at 1:625,000, the eight principal Hawaiian islands at mostly 1:100,000, and an Ontario Grenville regional extract at 1:250,000. The Ontario pack has eight source-assay points. The six points in source feature `67580` share its Flinton Group record. G6 falls on a separate Flinton Group polygon and K3 falls on a polygon mapped as granodiorite despite its sampled pelitic mineralogy. The survey scale and map interpretation limit the spatial association. The pack does not resolve the thin rock layers or local metamorphic isograds described in the paper. Additional jurisdictions, finer surveys and offshore formation coverage remain open. [Publisher footprints and downloads](Atlas-Packs.md) · [Field observations](Whetstone-Lake.md)

| Goal | What must be verified |
| --- | --- |
| [Earth formation-scale coverage](https://github.com/bnelabs/telludeck/issues/1) | Named survey units and contacts, source and scale, with a country and offshore coverage ledger that records gaps |
| [Earth terrain, bathymetry and ice beds](https://github.com/bnelabs/telludeck/issues/2) | Native elevation and depth units, datum, resolution, underlying data source and independent coastal, bathyal and polar controls |
| [Earth active faults, deformation and hazards](https://github.com/bnelabs/telludeck/issues/3) | Independently attributed structure, deformation, seismic and eruption evidence with measurable catalog completeness |
| [Earth plate history, stratigraphy and seafloor age](https://github.com/bnelabs/telludeck/issues/4) | Pinned rotation hierarchy, relevant geological age ranges and independent reconstructions |
| [Earth geochemical measurements and experimental petrology](https://github.com/bnelabs/telludeck/issues/5) | Persistent sample IDs, uncertainty, units and original experiment and measurement conditions |
| [Earth geophysics and subsurface data](https://github.com/bnelabs/telludeck/issues/6) | Gravity, magnetics, heat flow, depth and survey coverage with original units and reference corrections |
| [Moon regional map and terrain detail](https://github.com/bnelabs/telludeck/issues/7) | Regional mapping, native terrain resolution, control networks, polar checks and support footprints |
| [Moon mineral, thermal, gravity and sample observations](https://github.com/bnelabs/telludeck/issues/8) | Source products and separate evidence footprints, including observed and derived outputs |
| [Mars regional geology and quantitative relief](https://github.com/bnelabs/telludeck/issues/9) | Original detailed map products, geometric controls and terrain coverage from Jezero, Nili Fossae and a pole |
| [Mars orbital and rover observations](https://github.com/bnelabs/telludeck/issues/10) | Measured radar, spectra, gravity and rover data with uncertainty, coverage and original product IDs |
| [Cross-body data acquisition and coverage ledger](https://github.com/bnelabs/telludeck/issues/11) | Pinned and restorable source identifiers, checksums, terms, package status and declared gaps for each researched source |
| [Coupled Earth process models](https://github.com/bnelabs/telludeck/issues/12) | Pressure, temperature, fluids, tectonic histories and phase changes with independently tested model domains and balances |
| [Optional scientific emulators](https://github.com/bnelabs/telludeck/issues/13) | Reproducible training sweeps, held-out model errors, calibrated uncertainty and checks outside the training domain |

The ledger should distinguish an available public product, a layer packaged for offline use, an interpretation compiled from observations, and a location where source observations are unavailable. Formation names, selections of active faults, mineral abundances and reaction inputs retain their independent evidence. [Milestones](https://github.com/bnelabs/telludeck/milestones)
