# Offline projects

A project pins a source polygon, a georeferenced laboratory record, and a simulation. It contains the complete survey and assay records, the chosen model inputs and the result. Keep the corresponding atlas pack in the offline workspace so the app can verify the records and repeat the calculation.

## Whetstone Lake

Install the Ontario Grenville pack. Open **Simulation → Compare scenarios → Build a project from a mapped assay**, select a laboratory specimen, and choose a survey polygon that contains its collection location. The measured chemistry supplies the bulk. The app starts with an illustrative pressure–temperature path and shows the retained-water assumption and measured iron basis in the result. Choose **Save offline project** when reviewing the binding. Use **Import** to reopen a saved project. [Whetstone Lake observations](Whetstone-Lake.md) · [Pack and coverage](Atlas-Packs.md)

```sh
export MANTLUME_ATLAS_PACKS=/path/to/earth-ontario-grenville
telludeck project assays
telludeck project save examples/whetstone-g2-project-setup.json /tmp/whetstone-g2-project.json
telludeck project open /tmp/whetstone-g2-project.json /tmp/whetstone-g2-replayed.json
```

`project assays` lists each selection object for the local pack. In a `mantlume-project-setup/1` file, replace `assay` with a chosen selection and `formation` with the desired polygon. The polygon and assay must be on the same body. The selected assay replaces the experiment's chemistry and location. Other model settings come from the setup. For example, the G2 project uses the raw Table B.4 XRF and iron titration, while the alpha.7 comparison uses the paper's derived bulk and modeled ferric fraction. [Source observations](https://hdl.handle.net/1880/114190) · [Comparison study](https://doi.org/10.1093/petrology/egad071)

G2 is field specimen JFW-26. CGMC feature `67580`, source PID `2011_OGS_FID_020490`, is the Flinton Group polygon at its collection point. The original survey scale is 1:250,000. The record reports a group and lithology. The sample report gives dry oxide weights plus loss on ignition and includes a flag that analytical uncertainty was unreported. The pack retains both the source NAD83 UTM position and the reprojected geographic coordinates. [Canada Geological Map Compilation](https://doi.org/10.4095/pf995j5tgu) · [Dissertation tables B.1, B.2 and B.4](https://hdl.handle.net/1880/114190)

## Coupled Whetstone Lake transect

With the same Ontario Grenville pack installed, import either version 0.5.0 Whetstone project to verify the field reference or the warmer boundary sensitivity. The saved setup adds transect stations, a burial history, overburden, column properties and phase escape rates. Open **Simulation → Compare scenarios → Whetstone Lake burial and extraction** to run the reference setup directly in the native app. [Transect and verification](Coupled-Transect.md) · [Download the saved projects](https://github.com/bnelabs/mantlume/releases/tag/v0.5.0)

## Reopen and verify

Reopening compares the current source record and assay to the saved copies, checks containment at the collection point and recalculates the simulation. Simulation numbers must agree to `1e-10 × (1 + max(|saved|, |replayed|))`. Phase labels, model and input metadata must agree. A mismatch identifies the failed check. A saved project can carry an earlier app version if the scientific contract and outputs match.

To rebuild the data pack, extract `gpkg/cgmc.gpkg` from Open File 9169 and run `tools/prepare_whetstone_pack.py` in the existing GIS preparation environment with Fiona, NumPy, pyproj, rasterio and Shapely. The tool verifies the GeoPackage SHA-256 and uses the source footprint and the eight Whetstone records in the repository fixture. TelluDeck itself opens the resulting files offline without Python. [Source DOI](https://doi.org/10.4095/pf995j5tgu) · [Preparation code](https://github.com/bnelabs/mantlume/blob/main/tools/prepare_whetstone_pack.py)

The packaged G2 project reopened byte for byte on a second Apple Silicon host running macOS 15.8.2 with network calls denied. [Replay log](https://github.com/bnelabs/mantlume/actions/runs/46834662746) · [Version 0.2.0 assets](https://github.com/bnelabs/mantlume/releases/tag/v0.2.0)

Projects may also carry a `terrain` selection pinning the elevation source and its vertical datum. The program samples the native grid cell containing the assay map location. It verifies that value again when the project is reopened. [Apollo 15 and Curiosity projects](Planetary-Projects.md)
