# Study workspace

Open **Study** in the local candidate or import a saved coupled project. The native workspace starts with collapsed layer controls. Expand **Layers** to toggle installed layers and choose **Site view** or **Regional view** to change the screen scale. The dashed outline marks the evidence search area. The underlying publisher record and its source scale or native cell resolution are in the inspector. An offline overview stays visible while optional imagery loads or fails.

Use **Tab** and **Shift–Tab** to move between controls and **Return** to activate a control. In the burial section, **Left Arrow** and **Right Arrow** step through the modeled frames. The workspace preserves the selected location, visible layers, area and frame while switching between map and section. The inspector exposes active source records separately, including co-located measurements. A position grid or a rounded coordinate does not assign a numeric location uncertainty.

## West Buchan

Install both offline West Buchan packs and open the saved Kinnairdy project. Select **Evidence** to inspect the bound 43945 whole-rock assay, survey polygon and contextual records. The 1:625,000 survey provides mapped context. The S93839 thin section and nearby monazite analyses have independent specimen identities. The whole-rock measurement enters the solver. Observed phase presence is reserved for comparison at the thermal peak, using a modeled 0.10 wt% threshold. The source gives no modes for 43945. [West Buchan data and methods](Buchan-Transect.md)

In **Assistant**, choose **Preview water sensitivity**, enter the retained water amount and inspect the inputs and citations. **Approve and run** replays the original project and runs a separate scenario. It keeps the original assay, oxidation, burial path, heat model and extraction settings. The 1.5 g per 100 g dry reference reaches 541.79 °C and matches five of the six source phase flags. At 0.75 g per 100 g dry, three phases cross the comparison threshold. Sillimanite remains below it in both. The weight percentage is relative to the modeled wet parcel.

**Save cited study receipt** writes both projects, the approved plan and its digest, the model identities, and the phase comparison. **Import** replays the receipt offline. The **Model** tab still opens the original linked plots and the optional manuscript exporter.

## Dorset and Balfour

Restore Dorset at the published Ringstead coordinate. The PBDB snapshot retains all 10 returned occurrences in collection `col:1612`, including the 154.8–149.2 Ma source interval and unreported position accuracy. The reported point lies within BGS polygon `WWAK`. The source age intervals overlap. The inspection report retains both intervals and the ICS 2026/06 display edition. A measured stratigraphic section and collection precision are required to assign a bed. [Paleobiology Database methods](https://doi.org/10.1017/PAB.2015.39) · [BGS national survey](https://www.bgs.ac.uk/datasets/bgs-geology-625k/)

Restore Balfour from its heat-flow observation report and select **Open section**. Its north–south projection draws measured flux and the reported uncertainty when available. Balfour `R24-005025` reports 36.3 mW/m² with 0.9 mW/m² uncertainty. The output records the W/m² conversion and both values' workbook addresses. A conductive calculation still requires registered depths and temperatures, in-situ conductivity and boundary conditions. The test snapshot has no heat-flow observations within 25 km of Kinnairdy. Three rows enter its 250 km search, and the closest is 152.38 km away. These present-day measurements do not drive the Ordovician solver. [GFZ IHFC v2026.03](https://doi.org/10.5880/fidgeo.2024.014)

In **Evidence**, choose **Export** to save a pinned observation report. **Import** rebuilds the same location report using its installed sources. It rejects changed records and identifies absent pack editions.

## CLI and MCP

Use a JSON location with `body`, `site` containing `latitude` and east-positive `longitude`, and optionally `radius_km`. The default is 25 km. The evidence report describes the exact spatial rule for each record. Point distances use the atlas sphere, local trace distances are proposed, and mapped polygons use containment. Grid cells report outside-footprint and missing-cell status separately. A proximity relation never establishes specimen equivalence.

```sh
telludeck study read LOCATION.json EVIDENCE.json
telludeck study preview BUCHAN.json 0.75 PREVIEW.json
telludeck study execute BUCHAN.json PREVIEW.json APPROVED_SHA256 RECEIPT.json
telludeck study replay RECEIPT.json
telludeck study replay EVIDENCE.json
```

Use the value of `plan_sha256` from the reviewed preview. Evidence and receipts use the installed pack editions and full file digests. The matching MCP tools are `read_study_observations`, `preview_study_run`, `execute_study_run`, and `replay_study_run`. [Agent tool contracts](Agent-Integration.md)

The optional TelluDeck Paper companion exposes **Ask local model**. Enter an explicit loopback endpoint and model ID, then inspect the precise data to share and approve sending it. The context contains the study location, a bounded set of active record summaries, the selected frame and already-calculated peak metrics. The model returns advisory text and citations drawn from the supplied record IDs. An optional water suggestion opens a fresh deterministic preview for approval. The solver, replay and export are available with the companion disconnected.

## Verification

Stage the pinned BGS and West Buchan packs, PBDB Dorset, BRITROCKS S93839 and IHFC control. Run the same binary on the same inputs through the CLI and all three MCP editions. [Full release controls](Compatibility.md)

```sh
python3 -B tools/validate_study_workspace.py /path/to/mantlume /path/to/buchan.json NEW_OUTPUT
```

The IHFC preparation command below requires the existing GIS preparation environment and the optional companion. It verifies the two original v2026.03 source exports, checks selected cell types against the independent text rows and regenerates the three attributed observations. [Source download and data dictionary](https://datapub.gfz-potsdam.de/download/10.5880.FIDGEO.2024.014-VEueRf/)

```sh
python3 -B tools/prepare_ihfc_control.py MANTLUME_PAPER IHFC.xlsx IHFC.txt NEW_OUTPUT
```
