# Scientific exports

The **Export** button offers the formats below for the last computed calcite scenario or the conventional calcite cell. CSV, workbook and JSON include inputs and a model identifier.

| Format | Contents |
| --- | --- |
| CSV | Time, dissolved calcium and carbon, remaining solid, net extent and saturation index. Repeated input columns make a row self-describing. |
| XLSX | Spreadsheet with separate trajectory and model-input worksheets. Numeric cells retain their numeric type. |
| PDF | Single-page calculation summary with plot, input values and final state. |
| JSON | Model ID, app version, input parameters, temporal results, dissolved species and calcium material-balance residual. |
| AVI | Uncompressed 640 × 360 trajectory chart animation, 60 frames at 15 frames/s. Can be transcoded in a compatible video editor. |
| OBJ | Calcite geometry for the conventional unit cell. The coordinate unit is the ångström. Display spheres are finite polygon meshes. |

## Reproduce a run

```sh
palikoi simulate --input input.json --frames 121 --output results.xlsx
palikoi simulate --input input.json --frames 121 --output results.pdf
palikoi simulate --input input.json --frames 121 --output trajectory.avi
palikoi simulate --input results.json --frames 121 --output repeated.json
```

Supply a JSON input object or a previous result JSON containing the `inputs` object. The command makes a new run from the parameters. Use the same build and selected output frame count to reproduce the time samples. Keep original CSV records for sample names and source descriptions.

```json
{
  "ph": 7.65,
  "calcium_molkg": 0.00045,
  "carbon_molkg": 0.0012,
  "ionic_strength_molkg": 0.01,
  "calcite_molkg": 0.004,
  "area_m2kg": 1.1,
  "rate_molm2s": 2.8e-8,
  "duration_h": 24
}
```

The OBJ geometry can be exported using `palikoi simulate --output calcite.obj`. The current AVI records the chart and its time cursor. Map and crystal playback exports are planned with the visualization milestone. [Roadmap](https://github.com/bnelabs/palikoi/blob/main/ROADMAP.md)

## Whole-rock JSON

Whole-rock paths contain pressure in GPa, temperature in °C, phase weights in percent of the modeled wet bulk, and solid volume percentages. The embedded `request` replays through `palikoi experiment`. A phase-diagram JSON contains `path_request`, axes, the sampled path and sections for the original and swept compositions. Its nodes are ordered by pressure row and temperature column, starting at the lowest coordinates. Each cell status covers the four adjacent nodes on these axes. Replay its `path_request` through `palikoi phase-diagram`. [Diagram method](Methods.md#sampled-pressuretemperature-diagrams)

The development build exports trajectory, phase and component CSV tables for saved coupled projects. The command verifies the project offline before exporting. The tables share a step index and record the solver status and source identifiers. [Commands, join keys and CSV units](Projects.md#export-a-coupled-trajectory)

The terrain-section CSV records distance, coordinates, the containing native grid cell, elevation, datum and coverage status for each sample. [Terrain section and CSV fields](Atlas-Packs.md#terrain-sections)

From a replay-verified project, **Research paper** exports Word and LaTeX drafts, editable equations, source-linked figures and supplements through the optional Palikoi Paper companion. [Paper evidence and supported simulations](Research-Papers.md)

## Read Excel evidence with CraftLibs

The optional Palikoi Paper companion reads selected worksheet rows offline using the pinned `craft-xlsx` reader. Name a worksheet and give its inclusive, one-based row range. The `palikoi-workbook-extract/1` JSON records the workbook SHA-256, worksheet identity, original cell addresses, stored value types, formulas and reader warnings. Earlier extracts use the `mantlume-workbook-extract/1` identifier.

```sh
palikoi-paper extract-workbook results.xlsx Trajectory 1 12 > trajectory-cells.json
```

A cell with a formula retains its stored result and formula separately. The reader never evaluates formulas. A scientific importer must validate the worksheet schema, units and applicability before a cell becomes a model input. Retain the original workbook and the extraction for reproducibility. The core app continues to write the existing scientific CSV, XLSX and JSON contracts. The companion uses CraftLibs for the editable manuscript, Word and PDF output, figures and atomic bundle writes. [CraftLibs workbook reader](https://raw.githubusercontent.com/storytold/craft-libs/58cc5b81edbfaaea017e72936f219cb3be603657/crates/xlsx/README.md) · [Manuscripts and companion build](Research-Papers.md)

## Offline browser viewer

```sh
palikoi project export-viewer STUDY_OR_ANALYSIS.json STUDY.html
```

The dossier supports assembled geological sections with terrain, interpreted units, geographic positions, registered gravity and heat flow, and reaction contours. Switching between along-section plots keeps the nearest source distance. Analytical age and Lu–Hf plots show uncertainty bars wherever the verified receipt reports them.

Open the single HTML file in a browser. Select the local geology map, a pressure–temperature path, an individual phase, or another available plot. For `palikoi-implicit-3d/1`, `palikoi-krige-3d/1`, `palikoi-structural-fabric/1`, `palikoi-paleostress/1`, and `palikoi-paleomag-directions/1` receipts, the **Interactive 3D & stereonet workstation** HTML5 `<canvas>` provides offline pointer/keyboard 3D mesh orbiting, Z-layer volume slicing, and rotatable Schmidt/Wulff stereonet inspection without external network dependencies. Drag to pan, use the zoom controls, and double-click to reset. The record slider links the supported time-series plots. **Verify embedded record** checks the saved result, mapped geometry and diagnostic figures against their SHA-256 pins. The exporter replays supported projects, `research` analyses, and Study receipts with their installed packs. Saved QA reports include their figures and archived findings.
