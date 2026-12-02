# Research workflows

## Aqueous field geochemistry and carbonates

Import field and laboratory points with their sample IDs and source. Compare the terrain, mapped rock and tectonic context to choose transects or related samples. Run buffered speciation and kinetics as a controlled sensitivity experiment. Anchor pH and molal inventories to measurements. Sweep reactive area and kinetic parameters to identify which assumptions dominate a result. Export the input JSON and sheet used for a figure, with metadata and model version attached.

This workflow fits bench and carefully buffered systems. A reactive-transport or sequestration study also needs solute influx, diffusion or advection, rock volume fractions, wetted surface, porosity, temperature, gas exchange and applicable thermodynamic data.

## Crustal petrology and igneous differentiation

Use sample IDs to link bulk oxides, mineral assays, petrography and measured coordinates to independently mapped formations and age intervals. For future phase diagrams, construct pressure–temperature–composition paths, redox and fluid variables, then compare predicted phase appearance intervals, proportions and melt chemistry against a held-out set of LEPR experiments. An error bar on an oxide analysis can change an inferred phase boundary more than an extra decimal digit in the solver.

An expert baseline combines constrained Gibbs-energy minimization or a tested petrological engine with calibrated solution models. Select a thermodynamic dataset appropriate to the pressure, temperature, water and composition window. Record alternative stable assemblages and neighboring conditions rather than forcing a unique tectonic inference from a single chemical match. [MAGEMin paper](https://doi.org/10.1029/2022GC010427) · [LEPR](https://www.iedadata.org/services/data-access)

## Planetary analogs and sample context

Compare lunar and Martian mapped units with the distinct measurements used to interpret them. For a candidate landing site, intersect mission footprints, valid spectra, elevation and model-age estimates at their native resolutions. Associate candidate minerals with spectral diagnostics and returned-sample or meteorite chemistry. Treat observational gaps and non-detections as explicit values. An atlas unit can provide the geographic hypothesis, while a mineral phase or temperature claim depends on the appropriate measurement and uncertainty. [NASA PDS geosciences](https://pds-geosciences.wustl.edu/dataserv/) · [Astromat](https://astromat.org/)

## Tectonic reconstruction and coupled calculations

Assign sample, dated geological unit and present-day lon/lat first. A reconstruction uses a plate ID, a finite-rotation hierarchy, a pinned reference frame and an age estimate, and returns a paleoposition with uncertainties. For a forward calculation, pass explicit physical states or observations across coupled models. Preserve the age convention, coordinate transform, units, temperature, pressure, composition, missing data and source for every join.

A research-grade coupling milestone requires spatially and temporally consistent observations, conservation checks, convergence under refinement, separately calibrated parameters and independent test cases. Surface maps can stratify a simulation domain or furnish regional priors. Subsurface structure and chemical inventories must come from suitable measurements or clearly stated model assumptions. [Roadmap](https://github.com/bnelabs/telludeck/blob/main/ROADMAP.md)
