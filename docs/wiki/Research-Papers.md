# Research manuscripts

Open a saved project and choose **Research paper…**. Enter a study radius from 0.1 to 500 km, with 25 km as the default. **Open manuscript editor** opens the editable draft. **Save evidence JSON** is available in the dependency-free core.

The draft includes the research question, study area, methods, inputs and units, equations, results, interpretation limits, and a reproducibility statement. Its evidence includes the saved assay, mapped unit and terrain record, where provided. The search uses same-body installed packs. It gathers point observations within the radius on the body's reference sphere and checks the site against other map and grid layers. The supplement preserves source records, pack versions, coordinate and vertical references, layer digests, and the count of records found per layer. Detailed nearby point rows have a shared 4 MB budget. The manuscript reports retained row counts alongside matches. [Replay and pinning](Projects.md#reopen-and-verify) · [Atlas data and source terms](Release-Data.md)

## Edit and export

- Use **Add block** for a section, prose, web link, attachment, table or equation. The same menu includes tables, figures and equations generated from the replay. Select a block to edit it, move it or exclude it from the manuscript.
- Paste tab-separated rows into a custom table. Write LaTeX in a custom equation block. Add source URLs as links, or attach files to the portable bundle. An individual attachment can use up to 32 MB, with 96 MB total per bundle.
- Use **Citations** to insert an author–date reference or add a source with its authors, year, title and publisher or journal. A citation marker such as `[[source-id|p. 12]]` adds a pinpoint citation. Uncited records stay in the edit file so they can be used later. The printed reference list includes cited records. Review any incomplete source fields before submission. [Open University Cite Them Right Harvard guide](https://university.open.ac.uk/library/referencing-and-plagiarism/quick-guide-to-harvard-referencing-cite-them-right)
- **Save layout** stores a JSON draft for editing later. **Open layout** checks the verified project and study-area digests. Export editable Word, PDF, or both. The bundle includes the author's layout, a LaTeX copy, original evidence, SHA-256 checksums, and SVG and 1800-pixel PNG figures. Attachments and model playback travel alongside the manuscript.

| Supported replay | Study output |
| --- | --- |
| Coupled burial and extraction | Pressure–temperature path, phase abundance, cumulative fluid and melt extraction, measured assay and three step-indexed CSVs |
| Standalone metapelite | Pressure–temperature path, selected phase abundances, measured bulk composition and full equilibrium results |
| Apollo modal partitioning | Measured trace assay and model melt for the first saved case, plus all saved cases and their uncertainties in the verified JSON |
| Mars dry CIPW norm | Mineral weights for the prescribed ferric-iron scenarios and the measured APXS assay |

Modeled pressure–temperature paths get a GIF with the saved step and elapsed time. Word uses editable native equations and tables. PDF uses the same block order and Harvard citations, with typeset equations, figures and page numbers.

## Command line

Register the required atlas packs before requesting evidence. The core replays the original calculation and binds a version-two content pin to the exported copy. The companion verifies the serialized project and study-area digests before rendering.

```sh
telludeck project export-paper PROJECT.json EVIDENCE.json --radius-km 25
mantlume-paper template EVIDENCE.json > EDITOR-TEMPLATE.json
mantlume-paper EVIDENCE.json NEW_PAPER_FOLDER --format both --author "Author Name" --question "Research question"
mantlume-paper EVIDENCE.json ANOTHER_PAPER_FOLDER --format pdf --manuscript manuscript.json
```

The template response contains a `manuscript` object and a list of available model and evidence blocks. Pass the edited `manuscript` object as a standalone JSON file. The bundle stores it as `manuscript.json`. A relative attachment path resolves against the layout's folder. Preserve the project, its installed pack editions and source terms with the export.

## Optional local AI draft

The companion saves the manuscript's evidence summary and citations in `ai-prompt.txt`. An opt-in request can send that prompt to an existing loopback API and save a separate `ai-draft.txt` for author review. The manifest records the prompt digest, endpoint, model and request outcome. Replay and document rendering work offline. [CraftLibs AI interface](https://github.com/storytold/craft-libs/tree/58cc5b81edbfaaea017e72936f219cb3be603657/crates/ai)

```sh
mantlume-paper EVIDENCE.json NEW_PAPER_FOLDER --ai-endpoint http://127.0.0.1:11434/v1 --model YOUR_MODEL_ID
```

## Build and verify

The optional companion has its own Cargo manifest. It uses the pinned CraftLibs toolkits for document structure, Word, PDF, LaTeX, equation conversion, PNG, SVG, GIF and atomic filesystem operations. It also reads selected Excel worksheet rows with cell-level provenance. The macOS package contains a native editor and the two executables. [Workbook extraction](Exports.md#read-excel-evidence-with-craftlibs) · [Pinned CraftLibs source](https://github.com/storytold/craft-libs/tree/58cc5b81edbfaaea017e72936f219cb3be603657) · [Packaging](../../tools/package_macos.sh)

```sh
CARGO_TARGET_DIR="$(mktemp -d)" cargo build --locked --release --manifest-path tools/mantlume-paper/Cargo.toml
bash tools/package_macos.sh /path/to/mantlume /path/to/TelluDeck.app /path/to/mantlume-paper /path/to/craft-libs
```

With the published projects and their packs staged by version, `tools/validate_paper_export.py` checks the five study bundles, evidence pins, manuscript formats, equations, figures and scientific supplements.
