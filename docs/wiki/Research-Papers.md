# Research manuscripts

Open a saved project and choose **Research paper…**. Enter a study radius from 0.1 to 500 km, with 25 km as the default. **Open manuscript editor** opens the editable draft. **Save evidence JSON** is available in the dependency-free core.

The draft includes the research question, study area, methods, inputs and units, equations, results, interpretation limits, and a reproducibility statement. Its evidence includes the saved assay, mapped unit and terrain record, where provided. The search uses same-body installed packs. It gathers point observations within the radius on the body's reference sphere and checks the site against other map and grid layers. The supplement preserves source records, pack versions, coordinate and vertical references, layer digests, and the count of records found per layer. Detailed nearby point rows have a shared 4 MB budget. The manuscript reports retained row counts alongside matches. [Replay and pinning](Projects.md#reopen-and-verify) · [Atlas data and source terms](Release-Data.md)

## Edit and export

- Use **Add block** for a section, prose, web link, attachment, table or equation. The same menu includes tables, figures and equations generated from the replay. Select a block to edit it, move it or exclude it from the manuscript.
- Paste tab-separated rows into a custom table. Write LaTeX in a custom equation block. Add source URLs as links, or attach files to the portable bundle. An individual attachment can use up to 32 MB, with 96 MB total per bundle.
- Use **Citations** to insert an author–date reference or add a source with its authors, year, title and publisher or journal. A citation marker such as `[[source-id|p. 12]]` adds a pinpoint citation. Uncited records stay in the edit file so they can be used later. The printed reference list includes cited records. Review any incomplete source fields before submission. [Open University Cite Them Right Harvard guide](https://university.open.ac.uk/library/referencing-and-plagiarism/quick-guide-to-harvard-referencing-cite-them-right)
- **Save layout** stores a JSON draft for editing later. **Open layout** checks the verified project and study-area digests. Export editable Word, PDF, or both. The bundle includes the author's layout, a LaTeX copy, original evidence, SHA-256 checksums, and SVG, vector PDF and 1800-pixel PNG figures. Attachments and model playback travel alongside the manuscript.

| Supported replay | Study output |
| --- | --- |
| Coupled burial and extraction | Pressure–temperature path, phase abundance, cumulative fluid and melt extraction, measured assay and three step-indexed CSVs |
| Standalone metapelite | Pressure–temperature path, selected phase abundances, measured bulk composition and full equilibrium results |
| Apollo modal partitioning | Measured trace assay and model melt for the first saved case, plus all saved cases and their uncertainties in the verified JSON |
| Mars dry CIPW norm | Mineral weights for the prescribed ferric-iron scenarios and the measured APXS assay |

Modeled pressure–temperature paths get a GIF with the saved step and elapsed time. Word uses editable native equations and tables. The PDF manuscript embeds vector charts and maps. The LaTeX copy uses the individual figure PDFs.

For an energetic coupled project, the manuscript includes the garnet-core mass balance, phase enthalpy equation and interval energy budget. The supplement includes the heat and core columns from the verified v3 replay. [Coupled model inputs and accounting](Coupled-Transect.md#optional-heat-exchange-and-garnet-fractionation)

## Command line

Register the required atlas packs before requesting evidence. The core replays the original calculation and binds a version-two content pin to the exported copy. The companion verifies the serialized project and study-area digests before rendering.

```sh
palikoi project export-paper PROJECT.json EVIDENCE.json --radius-km 25
palikoi-paper template EVIDENCE.json > EDITOR-TEMPLATE.json
palikoi-paper EVIDENCE.json NEW_PAPER_FOLDER --format both --author "Author Name" --question "Research question"
palikoi-paper EVIDENCE.json ANOTHER_PAPER_FOLDER --format pdf --manuscript manuscript.json
```

Use `--citation-style harvard|agu|gsa|nature|elsevier` to select citation and reference formatting. The bundle includes BibTeX, RIS and CSL-JSON for the full editable reference pool. Harvard is the default. Nature references follow order of first citation. The editable layout accepts an `authors` array with a name, `affiliations`, a full `orcid` URI and `credit_roles` for each author. It also accepts three to five `highlights` and an editable `plain_language_summary`. Author metadata appears in Word, LaTeX and PDF. [ORCID identifier format](https://support.orcid.org/hc/en-us/articles/360006897674-Structure-of-the-ORCID-Identifier) · [CRediT taxonomy](https://credit.niso.org/)

`palikoi study export-paper RECEIPT.json EVIDENCE.json` accepts replayable analysis receipts, including geochronology, backstripping, Gibbs, uncertainty, cross-section workflows and saved `palikoi experiment` results. Its analysis evidence retains the exact replayed JSON and digest. The default draft includes domain figures for selected geochronology, basin, section and petrology outputs. `palikoi qa export-paper INPUT --out EVIDENCE.json` builds the five diagnostic visuals directly from the audited source. The companion exports these SVGs and tags their PNG versions at 300 DPI.

The geological section figure plots terrain elevations, sampled contact brackets, surface fault crossings and explicitly projected dips. For archived IODP core runs, a companion panel shows recovery and reported boundary picks on the local seafloor depth scale. Each section receipt retains the full survey and borehole records with their source pins.

Run `palikoi section assemble INPUT.json` with the section build receipt under `section` and its registered gravity and thermal receipts under `gravity` and `thermal`. The command verifies each receipt and requires the same section digest. Export the assembled receipt with `palikoi study export-paper` to show interpreted lithology and projected isotherms and reaction lines on the section, plus aligned gravity and heat-flow panels. Measured gravity stays visible alongside modeled values where supplied.

The geological-history strip uses the bundled ICS 2026/06 chart. It labels mapped age bounds, reported apparent ages and modeled events on separate rows. When the EarthByte 3.0 pack resolves the site's modern plate, the strip shows calculated paleolatitude over its available age range. Its supplement pins the topology and rotations and retains data gaps. Where analytical ages are available, a second panel shows the source's 2σ bounds and the descriptive kernel density. [ICS June 2026 update](https://stratigraphy.org/news/156) · [EarthByte 3.0](https://doi.org/10.5281/zenodo.14188878)

Combined result figures use the archived subsidence, thermal, P–T, phase, extraction, spectral and provenance series when available. For a standalone inversion, request `posterior_draw_limit` between 32 and 2048 to include a deterministic diagnostic subset for the posterior histogram and scatter panels. The full-chain diagnostics remain in the receipt.

The template response contains a `manuscript` object and a list of available model and evidence blocks. Pass the edited `manuscript` object as a standalone JSON file. The bundle stores it as `manuscript.json`. A relative attachment path resolves against the layout's folder. Preserve the project, its installed pack editions and source terms with the export.

New exports use `palikoi-paper-evidence/1`, `palikoi-manuscript/1` and `palikoi-paper-bundle/1`. Palikoi Paper reads saved evidence and layouts with the original `mantlume-*/1` labels and checks the same project and study-area digests. A layout saved from the current editor uses the Palikoi identifier. Use matching core and Paper builds when exporting new evidence.

## Hypothesis comparisons

`palikoi study export-paper COMPARISON.json EVIDENCE.json` replays a hypothesis comparison against its pinned inputs and prepares the manuscript evidence. Palikoi Paper checks the comparison digest and adds a table of the reserved-data scores to its default draft. The supplement retains the approved plan, hypotheses, observational sources and individual residuals. [Study approval and replay](Study-Workspace.md#competing-hypotheses)

When a suite includes a Bayesian run, the default Word and PDF drafts add fit WAIC, the largest split R-hat, the smallest effective sample size and any held-out log predictive density. The supplement preserves the full numerical precision and the individual calibration and validation records. The West Buchan draft shows the equal WAIC values alongside the poor mixing diagnostics. [West Buchan comparison](Study-Workspace.md#competing-hypotheses)

## Prose verification and reviewed edits

Choose **Check prose** in the editor to inspect warnings against the pinned evidence, including citation keys, record identifiers, numerical values, units and unacknowledged discrepancies. Each exported bundle archives `prose-verification.json` and records its digest and warning count in the manifest. Unresolved citation keys are marked in the rendered text. The verifier checks explicit claims it can identify in the text. Author review covers scientific interpretations, claims expressed indirectly and any warning before submission.

Choose **Edit manuscript prose** from a reviewed Study action. The assistant presents the line diff for one enabled prose block and the deterministic verifier's warnings. Approval saves a new layout constrained to the reviewed evidence, original layout, replacement and destination.

```sh
palikoi-paper verify-prose EVIDENCE.json DRAFT.txt
palikoi-paper verify-layout EVIDENCE.json MANUSCRIPT.json
palikoi-paper preview-edit EVIDENCE.json MANUSCRIPT.json NEW_LAYOUT.json < ACTION.json
palikoi-paper apply-edit EVIDENCE.json MANUSCRIPT.json NEW_LAYOUT.json --approve SHA256 < ACTION.json
```

The offline export saves the evidence summary and citations in `ai-prompt.txt`. Review or redact the prompt before using a loopback service for a separate draft. `preview-draft` prints the exact request. `ask-draft` verifies that approval and returns the proposed prose, its verification report and the prompt and reply digests. For a bundled draft, use the approval digest with `--ai-endpoint`, `--model` and `--approve-ai` on a new export that generates the same prompt. [Assistant request review](Agent-Integration.md#research-assistant-requests)

```sh
palikoi-paper preview-draft http://127.0.0.1:11434/v1 MODEL PROMPT.txt
palikoi-paper ask-draft http://127.0.0.1:11434/v1 MODEL PROMPT.txt EVIDENCE.json --approve SHA256
```

## Build and verify

The optional companion has its own Cargo manifest. It uses the pinned CraftLibs toolkits for document structure, Word, PDF, LaTeX, equation conversion, PNG, SVG, GIF and atomic filesystem operations. It also reads selected Excel worksheet rows with cell-level provenance. The macOS package contains a native editor and the two executables. [Workbook extraction](Exports.md#read-excel-evidence-with-craftlibs) · [Pinned CraftLibs source](https://github.com/storytold/craft-libs/tree/58cc5b81edbfaaea017e72936f219cb3be603657) · [Packaging](../../tools/package_macos.sh)

```sh
CARGO_TARGET_DIR="$(mktemp -d)" cargo build --locked --release --manifest-path tools/palikoi-paper/Cargo.toml
bash tools/package_macos.sh /path/to/palikoi /path/to/Palikoi.app /path/to/palikoi-paper /path/to/craft-libs
```

With the published projects and packs staged by version, `tools/validate_paper_export.py` checks the study bundles, evidence pins, manuscript formats, equations, figures and scientific supplements. Add `--west-buchan PATH` for the saved West Buchan project, then pass the EarthByte archive with `--plate-model PATH` to verify its reconstruction trace. Add `--analysis-controls` to verify IODP 313 backstripping and all five geochronology citation styles. Pass the local ETOPO2 pack with `--section-terrain PATH` to verify the three expedition core logs and the jointly registered section overlays.

Project manuscripts can include a local geological map from the bound survey's actual vector geometry and registered nearby observations. The archived study area records the map datum, scale, shape limits and source digests. IODP 313 backstripping additionally uses the cited M0027A depth and age context and tabulates the subsidence bracket due to paleowater depth. [M0027A source depths](https://doi.pangaea.de/10.1594/PANGAEA.761245) · [Browning et al. chronology](https://pubs.usgs.gov/publication/70060019)

## Round 3 synthesis & cross-disciplinary consistency

`palikoi-paper` automatically exports vector SVG/PDF and 300-DPI PNG figures (plus multi-panel composites when two to four diagnostics co-occur) across structural fabric/paleostress/restoration, isotope fractionation/AFC/York/cosmogenic, seismology/inversion/geodesy, 2D groundwater/kinetics/paleomagnetism, 3D implicit models/kriging, and `palikoi-consistency-audit/1` receipts. Whenever `palikoi-consistency-audit/1` is supplied (either directly or via `consistency_audit` + `consistency_audit_sha256`), the default draft adds a **Cross-Disciplinary Consistency & Open Tensions** section and native tables summarizing agreements, quantitative $\sigma$-tensions, and ranked falsifiable next steps. Strict `verify-prose` audits Round 3 units (`‰`, `m/s`, `nat`, `nT`, `km/s`, `nstr/yr`, `σ`, etc.) and flags unmentioned or falsely harmonized quantitative tensions. [Consistency audit and release](Consistency-Audit-and-Release.md)
