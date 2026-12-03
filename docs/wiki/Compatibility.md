# Compatibility and release verification

Palikoi was previously released as Mantlume. The new distributions provide `palikoi` and the legacy `mantlume` command. Use `PALIKOI_ATLAS_PACKS` for new configurations. The workbench reads the historic configuration variable and preferences. The preferred configuration path is `~/Library/Application Support/Palikoi` on macOS, `%LOCALAPPDATA%\Palikoi` on Windows and `${XDG_CONFIG_HOME:-~/.config}/palikoi` on Linux.

New macOS bundles use `com.bnelabs.palikoi` and `com.bnelabs.palikoi.manuscript`. Each imports older file-dialog preferences once, preserving values already stored under the new identifier. The core keeps the published project and pack identifiers and exact content hashes. New Study and Paper outputs use Palikoi format identifiers, with reader support for the previously published editions. [Study formats](Study-Workspace.md) · [Paper formats](Research-Papers.md)

The macOS and CLI previews use the same source. They read exact local calibration and observation files and optional planetary overviews from the Palikoi Reference Data folder. Begin a new session after adding files. [Set up and check reference data](Release-Data.md#set-up-local-reference-data)

Palikoi's public downloads target Apple Silicon on macOS. The local 0.9.0-alpha.4 candidate was built with macOS 13 as the deployment target and verified on macOS 27.2.1. The v0.5.0 reference projects have separate network-denied replay evidence from a hosted Apple Silicon runner. Repeating the candidate workflow on a second supported host from a published bundle is a release gate. [Previous second-host run](https://github.com/bnelabs/palikoi/actions/runs/46844875755)

The local 0.9.0-alpha.5 candidate adds borehole sections and paper evidence on the same macOS deployment target. The optional Palikoi Paper companion supports the five published project controls. The core verification reads the six pinned publisher tables and compares the section with the CLI and all three MCP protocol editions. [Borehole contract](Atlas-Packs.md#subsurface-sections) · [Paper inputs and outputs](Research-Papers.md)

The 0.9.0-alpha.6 candidate carries the versioned data inventory in its signed bundle. Candidate verification finds the exact versions of the embedded scientific files and exercises the researcher inventory, dataset lookup and Toluca calculation. The manuscript validator exercises both Word and PDF exports from the same saved evidence. [Literature inventory](Literature-Sources.md) · [Manuscript formats](Research-Papers.md)

| Contract | Candidate behavior | Verification |
| --- | --- | --- |
| `mantlume-project/1` | Reopens previously saved Earth, Apollo 15 and Curiosity evidence. | Compare the released source records and calculated fields against replay. |
| `mantlume-project/2` | Pins each referenced atlas pack manifest and layer by SHA-256. `project migrate` and `migrate_project` verify the supplied project and return the same pinned copy. | Reopen the migrated document byte for byte. Reject missing packs, changed survey data and modified calculated results. |
| Metapelite model versions | `project open` uses the saved equilibrium model. `project upgrade-model` verifies the archived v1 project and calculates a new v2 project with a separate digest report. | Compare fresh and reopened v2 results and retain the verified original archive. |
| Coupled energetics | `burial-column-equilibrium-extraction/v3` selects the optional heat and garnet-core ledgers. Existing v1 and portable v2 coupled projects replay on their recorded algorithms. | Compare archived replay bytes with the pre-change executable and check the v3 energy and mass ledgers. |
| `mantlume-atlas/1` | Runs installed Earth, Moon and Mars packs from extracted files. An optional Earth plate-model entry binds rotation and topology inputs. | Verify pack digests and run selected queries from the app, CLI and MCP. |
| Transect tables | `project export-transect` writes trajectory, phase and component tables that join on `step_index`. The v3 trajectory and component tables have new format identifiers and append heat and core columns. | Compare archived tables with the published projects and the new columns with the v3 JSON ledger. |
| Phase diagrams | `mantlume-metapelite-diagram-result/1` is the default rectangular grid. `palikoi-metapelite-adaptive-diagram/1` carries explicit sampled points and indexed leaf cells. | Compare matching CLI/MCP requests and check deterministic node ordering with the synthetic calibration. |
| Plate CLI and MCP | `atlas reconstruct` and `reconstruct_plate_points` accept exact plate IDs and finite ages in Ma. `atlas plate-topology` and `read_plate_topology` read whole-Ma frames. | Compare the shared outputs offline and verify all frames against the pinned reference. |
| MCP stdio | Negotiates 2025-03-26, 2025-06-18 and 2025-11-25. New model tools advertise their required pack identity and input schemas. | Check initialization, tool discovery and matched CLI results for new tools. [MCP commands](Agent-Integration.md) |

The signed Mac build replayed five checksummed projects from releases 0.2.0, 0.2.1 and 0.5.0 with networking denied. All five pack-pinned copies reopened byte for byte. The two coupled Whetstone cases matched the exported trajectory, phase and component rows. [Earth projects](Projects.md) · [Planetary projects](Planetary-Projects.md)

## Cross-platform scientific replay

Alpine Linux 3.24.4 ran under hardware virtualization on the same Apple Silicon Mac with no network device. The archived Apollo 15 and Curiosity controls use the same replay contract on both hosts. The Linux build rejected the original v1 Whetstone archive at its recorded numerical tolerance. The v2 migration starts on a host that independently verifies the legacy result.

Reviewed migrations covered the released standalone Whetstone project, the reference and warm coupled Whetstone projects, and the local west Buchan study. The largest old-to-v2 phase amount difference was 0.165 weight percentage points, in West Buchan. The warm-boundary control has 0.00116 wt% modeled garnet at its final step in v2. Both generations agree on the pressure and temperature trajectories within these controls. The pinned fixture records exact project data digests and the measured differences. [Migration command](Projects.md#upgrade-an-archived-metapelite-calculation) · [Versioned reference controls](../../tests/fixtures/portable-metapelite-v2-replay.json)

All four v2 Earth files were regenerated and reopened byte for byte on macOS ARM64 and the network-disabled Alpine ARM64 guest. The coupled cases matched their three CSV exports on both hosts. The full offline suites passed for the verified project contracts on each host, with 49 Rust tests on macOS and 44 on Alpine. The native live-API test runs separately as it requires network access.

Pack editions identify publisher inputs and transformations. A change to distributed source bytes requires a new pack version and content pins. Format names with a numbered suffix identify the serialized contract that produced them. For a change that alters stored meaning, assign a new format or algorithm version, publish a migration example and retain a fixture for each supported edition. Each generated report records the applicable version. Age values in exchanges use Ma where named `age_ma`. JSON numbers use a decimal point. Plain integer tokens can contain up to 1,024 decimal digits plus an optional minus sign. Imported tables keep their original notation and units as source fields. [Project migration](Projects.md) · [Source metadata and units](Literature-Sources.md)

### Format names for 1.0

Keep the following identifiers as the canonical names for their existing editions. A change in serialized meaning can introduce a new version with a compatible reader and migration where applicable.

| Exchange | Canonical identifiers |
| --- | --- |
| Reference data and timescale | `mantlume-release-data-sources/1`, `mantlume-earth-timescale/1` |
| Transect and terrain CSVs | `mantlume-transect-csv/1`, `mantlume-transect-phases-csv/1`, `mantlume-transect-components-csv/1`, `mantlume-terrain-profile-csv/1` |
| Subsurface | `mantlume-subsurface-section/1`, `mantlume-bgs-sobi-index/1`, `mantlume-iodp313-logs/1` |
| Earth publisher layers | `mantlume-macrostrat-map/1`, `mantlume-pbdb-collections/1`, `mantlume-usgs-qfaults/1`, `mantlume-bgs-rock-collections/1`, `mantlume-bgs-engineering-bedrock/1` |

## Reproduce a release check

Use `tools/validate_disciplinary_sources.py BINARY SOURCE_SNAPSHOTS OUTPUT` for the bounded Earth publisher controls. It checks the surveyed Grand Canyon footprint and a nearby miss, Dorset occurrence grouping, Westminster index length and precision, the regional BGS unit, a USGS fault trace, a BRITROCKS specimen, and the two original GEOROC files. Run the verifier with network access denied after saving the original publisher downloads. The verifier checks the source digests on reopening and compares the CLI with all three MCP editions. [Control values](../../tests/fixtures/disciplinary-source-controls.json) · [Publisher queries and commands](Literature-Sources.md#earth-survey-fossil-and-engineering-presets)

For each JSON snapshot, use the URL printed by `palikoi atlas source-query PRODUCT` with the default coverage and save the response under its listed name.

| Product | Snapshot filename |
| --- | --- |
| `macrostrat-map` | `macrostrat-geojson.json` |
| `macrostrat-columns` | `macrostrat-columns.json` |
| `macrostrat-map-sources` | `macrostrat-source34.json` |
| `pbdb-fossil-collections` | `pbdb-dorset.json` |
| `bgs-boreholes` | `bgs-sobi-london.json` |
| `bgs-engineering-bedrock` | `engineering-polygons` |
| `usgs-quaternary-faults` | `usgs-live.json` |
| `bgs-rock-specimens` | `kinnairdy-live.json` |

Save the original GEOROC files as `geo-anatolia-1.csv` and `geo-anatolia-2.csv`. Live publisher records may change. Each verification stores the digest of the tested snapshot. [Version 13.0 petrology files](Literature-Sources.md#georoc-petrology)

Run `cargo test --locked --offline` in a temporary Cargo output directory. Verify the exact packaged executable and the archive checksums on the test host. Stage the three published control releases in `controls/v0.2.0`, `controls/v0.2.1`, and `controls/v0.5.0` under one directory, with each pack extracted alongside its original archive and checksums. Put the extracted ETOPO2 pack under `terrain/earth-relief-etopo2`, the EarthByte pack under `earth-zahirovic-2022` and the extracted second study under `West Buchan`.

```sh
policy='(version 1) (allow default) (deny network*)'
sandbox-exec -p "$policy" python3 -B tools/verify_research_release.py /path/to/palikoi STAGED_INPUTS NEW_OUTPUT
```

The verifier stores independent check results and exits with a nonzero code when a check fails. The hosted **Offline project replay** workflow has a **research_suite** option for a published tag carrying the signed Mac app, the EarthByte zip, the West Buchan study zip and their checksums. Inspect the native atlas and linked views on macOS as part of the release review. [Pinned plate workflow](Plate-Reconstruction.md) · [Release data terms](Release-Data.md)

With the same candidate executable, prepare the portable cases on the archive host, then use their output directory on the second host.

```sh
python3 -B tools/validate_portable_model.py /path/to/palikoi STAGED_INPUTS PORTABLE ARCHIVE_REPORT --from-archive
python3 -B tools/verify_research_release.py /path/to/palikoi STAGED_INPUTS PORTABLE_HOST_REPORT --portable-projects PORTABLE
```
