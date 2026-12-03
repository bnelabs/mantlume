# Study workspace

Open **Study** or import a saved coupled project. The native workspace starts with collapsed layer controls. Expand **Layers** to toggle installed layers and choose **Site view** or **Regional view** to change the screen scale. The dashed outline marks the evidence search area. The underlying publisher record and its source scale or native cell resolution are in the inspector. An offline overview stays visible while optional imagery loads or fails.

Study radius, sensitivity preview and manuscript export use their own nonblocking panels. Select an input and enter its proposed value in **Preview sensitivity**. The Study screen displays the model's exact preview for approval. If the selected project changes while the input panel is open, reopen the preview for the newly selected project.

Import a saved geological section assembly, geochronology analysis, sensitivity report or inversion to open **Scientific charts**. Choose the quantity from the menu. Hover or select a point to see its value and reported uncertainty. **Previous**, **Next** and the plot's arrow keys step through values. Drag across the plot to zoom, then use **Reset zoom** or double-click to restore the extent. Switching among section quantities retains the selected distance. Plot export supports SVG, PNG and CSV. [Section and UQ inputs](Frontier-Methods.md)

Press **⌘K** to search commands, bodies and catalogued sites. Enter part of a name and press **Return** for the first result. Use **Tab** to reach a different result.

Use **Tab** and **Shift–Tab** to move between controls and **Return** to activate a control. In the burial section, **Left Arrow** and **Right Arrow** step through the modeled frames. The workspace preserves the selected location, visible layers, area and frame while switching between map and section. The inspector exposes active source records separately, including co-located measurements. A position grid or a rounded coordinate does not assign a numeric location uncertainty.

The Evidence inspector shows a chemistry screen for each selected assay. Review warnings and blockers against the original analytical record before using the assay. If closure cannot be evaluated, the inspector reports it as unassessed. Use the full dataset audit to evaluate replicates, censored measurements and map consistency. [Geoscience data quality](Data-Quality.md)

## West Buchan

Install both offline West Buchan packs and open the saved Kinnairdy project. Select **Evidence** to inspect the bound 43945 whole-rock assay, survey polygon and contextual records. The 1:625,000 survey provides mapped context. The S93839 thin section and nearby monazite analyses have independent specimen identities. The whole-rock measurement enters the solver. Observed phase presence is reserved for comparison at the thermal peak, using a modeled 0.10 wt% threshold. The source gives no modes for 43945. [West Buchan data and methods](Buchan-Transect.md)

In **Assistant**, choose **Preview sensitivity…**, select retained water, ferric iron fraction, an escape rate, or basal boundary temperature and inspect the inputs and citations. **Approve and run** replays the original project and runs the single-input scenario. The 1.5 g per 100 g dry water reference reaches 541.79 °C and matches five of the six source phase flags. At 0.75 g per 100 g dry, three phases cross the comparison threshold. Sillimanite remains below it in both. The weight percentage is relative to the modeled wet parcel.

**Save cited study receipt** writes both projects, the approved plan and its digest, the model identities, and the phase comparison. **Import** replays the receipt offline. The **Model** tab still opens the original linked plots and the optional manuscript exporter.

For an energetic coupled project, the approved sensitivity plan carries its heat and fractionation settings. The comparison records the sequestered garnet-core mass at the peak-temperature frame and the maximum thermal energy residual for each run. [Opt-in coupled settings](Coupled-Transect.md#optional-heat-exchange-and-garnet-fractionation)

## Research assistant

Open **Assistant → Ask research assistant** with Palikoi Paper installed. Choose a saved profile for Ollama, LM Studio, llama.cpp, vLLM, a custom loopback service, or an OpenAI-compatible HTTPS endpoint. The selected profile saves the API root, model ID and optional name of an environment variable. Launch Palikoi with that variable available when using a remote profile. Each remote request requires a preview and separate approval. [Provider configuration](Agent-Integration.md#research-assistant-requests)

**Prepare request** shows the destination, outgoing JSON and exact UTF-8 byte count. Turn off **Minimize Study coordinates, nearby records and prior turns** to include recent dialogue. **Choose action input** can add a 20-row table sample, settings from an existing research request, or editable blocks from a manuscript with its adjacent `evidence.json`. Inspect the outgoing data before choosing **Send reviewed request**.

**Review reply and actions** shows cited records, prose warnings and the prompt, request and reply digests. Choose a proposed action and **Prepare action preview**. After reviewing the parameters, input evidence and any output path, choose **Approve and run locally**. Save the resulting receipt to retain the preview and result digests.

| Action | Inputs and output |
| --- | --- |
| Sensitivity scenario | Bound coupled project. Change retained water, ferric fraction, escape rates, basal temperature or oxide weights in a separate simulated run. The pinned assay remains the baseline. |
| Competing hypotheses | Bound coupled project and a local suite. Candidate hypotheses and their model changes can be proposed. The reserved observations and any shared fit settings come from the selected suite. |
| Sobol sensitivity or Bayesian inversion | Existing CLI request for the chosen method. The proposal can change ranges, priors and sampling settings. The selected forward model and observed data supply the calculation. |
| Ingest and quality audit | Local assay table. Review the proposed column, unit and CRS mapping before writing a verified pack. The approved execution normalizes and audits the full source. |
| Edit manuscript prose | Saved manuscript layout beside its pinned evidence. Review the selected block's before-and-after diff and prose warnings. Approval saves a new layout. |

The CLI can replay the calculation and ingest cards without a model. Save the `review` object from the preview response as `REVIEW.json` and use its accompanying `approval_sha256`.

```sh
palikoi assistant preview ACTION.json --project PROJECT.json --target REQUEST.json
palikoi assistant execute REVIEW.json --approve SHA256 --project PROJECT.json --target REQUEST.json
```

For ingest, set `--target TABLE --destination NEW_PACK` when previewing and pass the same table as `--target` when executing. For manuscript edits use the companion's layout review commands. [Manuscript review](Research-Papers.md#prose-verification-and-reviewed-edits)

## Dorset and Balfour

Restore Dorset at the published Ringstead coordinate. The PBDB snapshot retains all 10 returned occurrences in collection `col:1612`, including the 154.8–149.2 Ma source interval and unreported position accuracy. The reported point lies within BGS polygon `WWAK`. The source age intervals overlap. The inspection report retains both intervals and the ICS 2026/06 display edition. A measured stratigraphic section and collection precision are required to assign a bed. [Paleobiology Database methods](https://doi.org/10.1017/PAB.2015.39) · [BGS national survey](https://www.bgs.ac.uk/datasets/bgs-geology-625k/)

Restore Balfour from its heat-flow observation report and select **Open section**. Its north–south projection draws measured flux and the reported uncertainty when available. Balfour `R24-005025` reports 36.3 mW/m² with 0.9 mW/m² uncertainty. The output records the W/m² conversion and both values' workbook addresses. Registered borehole depths and temperatures, in-situ conductivity and boundary conditions would allow an independent comparison with the modeled profile. The test snapshot has no heat-flow observations within 25 km of Kinnairdy. Three rows enter its 250 km search, and the closest is 152.38 km away. [GFZ IHFC v2026.03](https://doi.org/10.5880/fidgeo.2024.014)

In **Evidence**, choose **Export** to save a pinned observation report. **Import** rebuilds the same location report using its installed sources. It rejects changed records and identifies absent pack editions.

## CLI and MCP

Use a JSON location with `body`, `site` containing `latitude` and east-positive `longitude`, and optionally `radius_km`. The default is 25 km. The evidence report describes the exact spatial rule for each record. Point distances use the atlas sphere, local trace distances are proposed, and mapped polygons use containment. Grid cells report outside-footprint and missing-cell status separately. A proximity relation never establishes specimen equivalence.

```sh
palikoi study read LOCATION.json EVIDENCE.json
palikoi study preview BUCHAN.json 0.75 PREVIEW.json
palikoi study preview BUCHAN.json --parameter fe3_fraction 0.16 PREVIEW.json
palikoi study execute BUCHAN.json PREVIEW.json APPROVED_SHA256 RECEIPT.json
palikoi study analyze EVIDENCE.json ASSUMPTIONS.json ANALYSIS.json
palikoi study replay RECEIPT.json
palikoi study replay EVIDENCE.json
palikoi study replay ANALYSIS.json
```

Choose a single `--parameter` from `h2o_g_per_100g_dry`, `fe3_fraction`, `fluid_rate_per_myr`, `melt_rate_per_myr`, or `base_temperature_c`. The plan records the corresponding units and baseline. Use `plan_sha256` from the reviewed preview to approve that exact change. Evidence and receipts use the installed pack editions and full file digests. Observations use `palikoi-study-observations/2` with per-assay chemistry findings. Plans and receipts retain their first editions. Replay also accepts the previous `palikoi-study-observations/1` edition and `palikoi-study-plan/1` / `palikoi-study-receipt/1` formats. The matching MCP tools are `read_study_observations`, `preview_study_run`, `execute_study_run`, `analyze_study_observations`, and `replay_study_run`. [Agent tool contracts](Agent-Integration.md)

Export a saved project or replayable analysis with `palikoi project export-viewer INPUT.json NEW.html`. The exported file contains its own plot controls and evidence checks and can be opened offline. [Offline viewer exports](Exports.md)

For Dorset, `ASSUMPTIONS.json` can contain the proposed age of a horizon to compare with the pinned fossil collection and map unit intervals. `overlap_span_ma` measures their common interval. A bed assignment requires measured stratigraphy and collection precision.

```json
{
  "analysis": "stratigraphic-correlation",
  "collection_id": "col:1612",
  "polygon_id": "WWAK",
  "horizon_age_ma": {"older_ma": 156, "younger_ma": 152},
  "source": "Hypothetical age interval for the comparison"
}
```

For Balfour, provide a conductivity and surface temperature. The `steady-uniform-conductive-profile/v1` calculation uses the selected measured upward flux `q` and `T(z) = T(0) + q z / k`, with `z` in metres below the assumed surface. It assumes uniform conductivity and zero internal heating. The reported flux uncertainty propagates as `z σq / k`. For the illustrative inputs below the gradient is 12.1 K/km and the modeled temperature at 2,000 m is 34.2 °C with a flux contribution of ±0.6 °C. Both analyses store their inputs, cited observations and exact replay evidence in `palikoi-study-analysis/1`.

```json
{
  "analysis": "conductive-profile",
  "record_id": "R24-005025",
  "conductivity_w_m_k": 3,
  "surface_temperature_c": 10,
  "depths_m": [0, 1000, 2000],
  "source": "Assumed conductivity and surface temperature for the scenario"
}
```

The optional Palikoi Paper companion exposes **Ask research assistant**. Choose a loopback provider or explicitly select an HTTPS provider with an OpenAI-compatible chat-completions API. Enter the API root and model ID. HTTPS profiles use a named environment variable for the API credential. The app remembers the profile fields separately from the study.

**Prepare request** shows the destination, exact JSON body and UTF-8 byte count. The omission control removes coordinates, nearby records and prior turns. Inspect the request and choose **Send reviewed request**. Editing the request clears its approval. A changed study selection requires a fresh preview. The response includes the recorded SHA-256 hashes, evidence citations and checks for unsupported quantities or omitted phase discrepancies. Recent advisory turns can be shared in a subsequent request by clearing the omission control. [Claude OpenAI compatibility](https://platform.claude.com/docs/en/cli-sdks-libraries/libraries/openai-sdk) · [Gemini OpenAI compatibility](https://ai.google.dev/gemini-api/docs/openai)

Sensitivity suggestions cover retained water, initial ferric fraction, fluid or melt escape, and basal temperature. Choose one to prepare the existing deterministic preview, then approve it independently. Study replay and export work offline with the companion disconnected.

## Dated observations

Run `palikoi study analyze OBSERVATIONS.json ASSUMPTIONS.json RECEIPT.json` with `analysis` set to `geochronology-summary` or `luhf-evolution`. Enter `pack_id`, `version`, `layer_id` and the analytical `source`. Both analyses accept a `sample_id` filter. Weighted statistics accept `outlier_method`, and the Lu–Hf analysis accepts `crust_lu_hf` and `crust_lu_hf_2sigma`. Keep the pack installed to replay the receipt. [Age methods](Geochronology.md)

## Competing hypotheses

Use `palikoi study preview-suite PROJECT.json SUITE.json PREVIEW.json` with a `palikoi-hypothesis-suite/1`. Each hypothesis states its physical assumption and gives named changes to the coupled inputs. Put independent phase presence, phase mode, EPMA or cooling-age measurements in the suite's validation list. The preview hashes the exact project, validation data, model bindings and hypotheses.

Use the reviewed digest with `palikoi study execute PROJECT.json PREVIEW.json APPROVED_SHA256 COMPARISON.json`. The output contains each recalculated project and its scores against the same reserved set. Reopen it with `palikoi study replay COMPARISON.json`. The MCP tools `preview_study_run`, `execute_study_run` and `replay_study_run` use the same approval and evidence contracts. [Report export](Research-Papers.md#hypothesis-comparisons)

Standalone sensitivity and inversion results also replay via `palikoi study replay`. [Uncertainty methods](Methods.md#sensitivity-and-inversion)

To propagate a joint set of assumptions, select the `coupled-transect` forward model and provide the saved `project`, optional `fixed_changes`, and named observation `samples`. The same model is available to a hypothesis suite through its optional `bayesian` block. The comparison retains fit WAIC, convergence diagnostics and held-out predictive scores when those observations are present. The reserved records used by the phase and composition comparison keep their own IDs, units and sources.

In the West Buchan control, the source-pinned staurolite-zone assay and a coarse four-frame trajectory were shared across the reference and closed-fluid hypotheses. The inversion used a regional 550 °C constraint with an assumed 25 °C standard deviation. Both hypotheses gave WAIC 8.565. The maximum split R-hat was 1.552 and minimum effective sample size was 14.743, so this run gives no defensible model ranking. The phase observations used for comparison were held out of fitting. The CLI and MCP reproduced the approval and comparison with networking disabled. [Assay and independent constraints](Buchan-Transect.md)

## Verification

Stage the pinned BGS and West Buchan packs, PBDB Dorset, BRITROCKS S93839 and IHFC control. Run the same binary on the same inputs through the CLI and all three MCP editions. [Full release controls](Compatibility.md)

```sh
python3 -B tools/validate_study_workspace.py /path/to/palikoi /path/to/buchan.json NEW_OUTPUT
```

The IHFC preparation command below requires the existing GIS preparation environment and the optional companion. It verifies the two original v2026.03 source exports, checks selected cell types against the independent text rows and regenerates the three attributed observations. [Source download and data dictionary](https://datapub.gfz-potsdam.de/download/10.5880.FIDGEO.2024.014-VEueRf/)

```sh
python3 -B tools/prepare_ihfc_control.py PALIKOI_PAPER IHFC.xlsx IHFC.txt NEW_OUTPUT
```
