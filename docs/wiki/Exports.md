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
telludeck simulate --input input.json --frames 121 --output results.xlsx
telludeck simulate --input input.json --frames 121 --output results.pdf
telludeck simulate --input input.json --frames 121 --output trajectory.avi
telludeck simulate --input results.json --frames 121 --output repeated.json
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

The OBJ geometry can be exported using `telludeck simulate --output calcite.obj`. The current AVI records the chart and its time cursor. Map and crystal playback exports are planned with the visualization milestone. [Roadmap](https://github.com/bnelabs/mantlume/blob/main/ROADMAP.md)

## Whole-rock JSON

Whole-rock paths contain pressure in GPa, temperature in °C, phase weights in percent of the modeled wet bulk, and solid volume percentages. The embedded `request` replays through `telludeck experiment`. A phase-diagram JSON contains `path_request`, axes, the sampled path and sections for the original and swept compositions. Its nodes are ordered by pressure row and temperature column, starting at the lowest coordinates. Each cell status covers the four adjacent nodes on these axes. Replay its `path_request` through `telludeck phase-diagram`. [Diagram method](Methods.md#sampled-pressuretemperature-diagrams)
