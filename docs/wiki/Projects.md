# Offline projects

A project pins a source polygon, a georeferenced laboratory record, and a simulation. It contains the complete survey and assay records, the chosen model inputs and the result. New saves also record a checksum for every file in each referenced atlas pack. Keep the corresponding packs in the offline workspace so the app can verify the records and repeat the calculation.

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

With the same Ontario Grenville pack installed, import either version 0.5.0 Whetstone project to verify the field reference or the warmer boundary sensitivity. The saved setup adds transect stations, a burial history, overburden, column properties and phase escape rates. Open **Simulation → Compare scenarios → Whetstone Lake burial and extraction** to run the reference setup directly in the native app. [Transect and verification](Coupled-Transect.md) · [Download the saved projects](https://github.com/bnelabs/telludeck/releases/tag/v0.5.0)

### Export a coupled trajectory

In the development build for the next release, `project export-transect` resolves the local pack selections, reruns the calculation and verifies the saved records and result before writing. Choose a table with `--table` and supply a CSV destination or omit it to write to stdout. The default table is `trajectory`.

```sh
telludeck project export-transect whetstone-g2-project.json whetstone-g2-trajectory.csv
telludeck project export-transect whetstone-g2-project.json --table phases whetstone-g2-phases.csv
telludeck project export-transect whetstone-g2-project.json --table components whetstone-g2-components.csv
```

Each UTF-8 table row identifies the source assay, its geographic coordinates, the survey polygon and the versions of the app, coupled model, equilibrium solver and heat algorithm. The `step_index` is the zero-based position in the saved project's frames. Join tables for the same project on `step_index`. When combining separate projects, carry a project identifier of your choice as an additional key. All three tables include `equilibrium`, which reports `solved` or `search-limit`.

| Table | Format | Key within one project | Contents and units |
| --- | --- | --- | --- |
| `trajectory` | `mantlume-transect-csv/1` | `step_index` | Elapsed time in Myr, geological age in Ma, depth in km, vertical velocity in km/Myr (positive downward), pressure in GPa and temperature in °C. `phase_codes` lists the pre-extraction assemblage separated by `\|`. The bulk mass before extraction, retained mass after extraction, cumulative fluid and melt, and largest absolute component inventory residual are in kg per initial kg of modeled wet rock. The equilibrium residual is in weight percentage points of the pre-extraction parcel. |
| `phases` | `mantlume-transect-phases-csv/1` | `step_index`, `phase_code` | One row per reported equilibrium phase. Mass is wt% of the pre-extraction parcel, volume is cm³ per 100 g of that parcel, and solid vol% is relative to the total solid volume immediately before extraction. Empty volume cells indicate an unavailable measure or one that does not apply, as with solid vol% for fluid and melt. `phase_volume_method` identifies the versioned volume calculation. |
| `components` | `mantlume-transect-components-csv/1` | `step_index`, `component_code` | One row per modeled component, including zero amounts. Bulk composition is wt% of the pre-extraction parcel. Initial, retained, current-step fluid and melt, cumulative fluid and melt, and signed closure residual masses are in kg per initial kg of modeled wet rock. Retained and cumulative values include the current step's extraction. `O` is the excess-oxygen component on the model's iron basis and can be signed. |

The project JSON carries full phase compositions, provenance and inputs. Text starting with a spreadsheet formula character is prefixed with an apostrophe.

## Reopen and verify

The CLI and native app open both supported editions. `project open` retains the input edition. New saves use `mantlume-project/2` with the same `mantlume-project-setup/1` input.

| Saved project edition | Replay contract |
| --- | --- |
| `mantlume-project/1` | Checks the saved survey polygon record, assay and optional terrain sample, then reruns the pinned model. This edition covers the released Earth, Apollo 15 and Gale project files through v0.5.0. |
| `mantlume-project/2` | Adds a `pack_pins` array and verifies it before checking source records and repeating the calculation. It covers the packs referenced by the assay, survey, terrain and experiment evidence. |

Each pack pin records `body`, `id`, `version`, `manifest_sha256` and a `layers` map keyed by manifest layer ID. The manifest and all declared layer files are hashed in full as raw bytes with SHA-256 and stored as lowercase hexadecimal digests. A project lists each pack once, ordered by ID then version, with paths resolved at replay time. The pack archive and files outside the manifest are independent of the project pin. Reformatting `manifest.json` changes its digest. [SHA-256 standard](https://csrc.nist.gov/pubs/fips/180-4/upd1/final)

Reopening checks containment at the collection point and compares source records to their saved copies. Simulation numbers must agree to `1e-10 × (1 + max(|saved|, |replayed|))`. Phase labels, model and algorithm versions, and other model metadata must agree. The top-level simulation `app_version` may change as the project is replayed in a newer build. Diagnostics name a missing pack or indicate the differing pack file, record, algorithm field or calculated value. Field paths use JSON Pointer syntax with zero-based array indices.

To migrate a released project, install the original packs and write a separate file. The command checks the original project first and records the pack bytes installed for this migration. Verify old release assets with their published `SHA256SUMS.txt` before using them as the migration source.

```sh
telludeck project migrate whetstone-g2-project.json whetstone-g2-pinned.json
telludeck project open whetstone-g2-pinned.json
```

To rebuild the data pack, extract `gpkg/cgmc.gpkg` from Open File 9169 and run `tools/prepare_whetstone_pack.py` in the existing GIS preparation environment with Fiona, NumPy, pyproj, rasterio and Shapely. The tool verifies the GeoPackage SHA-256 and uses the source footprint and the eight Whetstone records in the repository fixture. TelluDeck itself opens the resulting files offline without Python. [Source DOI](https://doi.org/10.4095/pf995j5tgu) · [Preparation code](https://github.com/bnelabs/telludeck/blob/main/tools/prepare_whetstone_pack.py)

The packaged G2 project reopened byte for byte on a second Apple Silicon host running macOS 15.8.2 with network calls denied. [Replay log](https://github.com/bnelabs/telludeck/actions/runs/46834662746) · [Version 0.2.0 assets](https://github.com/bnelabs/telludeck/releases/tag/v0.2.0)

Projects may also carry a `terrain` selection pinning the elevation source and its vertical datum. The program samples the native grid cell containing the assay map location. It verifies that value again when the project is reopened. [Apollo 15 and Curiosity projects](Planetary-Projects.md)

### Upgrade an archived metapelite calculation

New metapelite projects record `equilibrium_model` in their setup. Earlier projects use the model recorded in their saved results. Use a host that verifies the old result with the original packs to upgrade an archived v1 project.

```sh
telludeck project open Whetstone-v1.json
telludeck project upgrade-model Whetstone-v1.json Whetstone-v2.json > Whetstone-upgrade.json
telludeck project open Whetstone-v2.json
```

The command requires a new output path. It prints the digests of the original and new project files and compares the computed temperatures, pressures, assemblages, phase amounts and extracted masses. Use the v2 file and the same packs for portable replay. `project migrate` adds pack pinning while retaining the recorded solver. [Cross-platform verification](Compatibility.md#cross-platform-scientific-replay)
