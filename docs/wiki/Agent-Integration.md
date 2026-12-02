# Agent integration

TelluDeck provides a local MCP server over stdio. The server reads newline-delimited JSON-RPC on stdin and writes protocol messages to stdout. It uses bundled data, with no calls to remote services. Download or build the app first and use the absolute path to its executable. In the packaged app the executable is `TelluDeck.app/Contents/MacOS/mantlume`.

## Tools

| Tool | Result |
| --- | --- |
| `list_sources` | Machine-readable source links and bundle scope |
| `list_atlas_packs` | Records and provenance for registered offline source packs |
| `list_atlas_catalog` | Curated offline atlas packs with source, scale, coverage and acquisition links |
| `list_geology_sources` | Public geological and planetary archives with available record levels, coverage, metadata and import options |
| `researcher_inventory` | Search the 500 ranked researchers and return paper citations and DOI links to related datasets |
| `literature_dataset_inventory` | Search publisher datasets by DOI, title, creator, publisher or terms, with exact paper relationships and verified model status |
| `read_toluca_assays` | Original whole-rock assay fields and units for all 13 published specimens or one specified sample ID |
| `run_toluca_assay_mixing` | Conservative concentration estimates from two selected measured specimens at specified mass fractions |
| `earth_timescale` | Pinned ICS Earth age intervals, with an optional `age_ma` lookup |
| `reconstruct_plate_points` | Modeled Earth coordinates, present-day inputs and finite-rotation chains for explicit plate IDs and ages |
| `read_plate_topology` | Whole-Ma topology statistics and optional resolved Earth boundary and network geometry with source IDs and links |
| `read_subsurface_section` | Borehole columns from an installed pack version, measured core recovery and interpreted seismic boundary rows with digests |
| `read_study_observations` | Pin installed source layers and inspect per-record identity, units, uncertainty and map relations at a location |
| `preview_study_run` | Prepare the exact bound assay, model assumptions, planned water change and approval digest |
| `execute_study_run` | Recheck the user-approved plan and run a separate, cited sensitivity |
| `replay_study_run` | Rebuild a study observation report or the verified model comparison from a saved receipt |
| `read_paper_evidence` | Replay a saved project and return the content-pinned project, citations, equations, CSV tables and installed observations within `radius_km` of the study site |
| `inspect_atlas_packs` | Exact source polygon records and available grid or nearby-feature results at a coordinate |
| `read_atlas_feature` | Original attributes for one vector feature by `pack_id`, `version`, `layer` and numeric `feature_id`, matching `telludeck atlas feature` |
| `find_places` | Up to 50 matching names, coordinates, feature types and source records for a body |
| `lookup_earth_lithology` | A dominant GLiM rock class from the Earth grid |
| `lookup_map_unit` | Earth lithology or a lunar/Martian unit code and description at a supplied coordinate |
| `reference_case` | The default synthetic water inputs and rate settings |
| `reference_experiment` | An editable pair of temperature cases using synthetic water |
| `run_calcite_experiment` | A versioned scenario comparison with optional atlas inputs, full trajectories and balance diagnostics |
| `reference_sulfate_experiment` | An editable experiment for comparing sulfate mineral equilibria |
| `run_sulfate_experiment` | Mixed and equilibrated aqueous composition, sulfate mineral changes and balances |
| `reference_trace_petrology_experiment` | Apollo sample chemistry and experimental partition data in an editable igneous case |
| `run_trace_petrology_experiment` | Modeled melt and solid compositions for three trace-element redistribution processes |
| `reference_metamorphic_path` | Editable Glen Roy burial and exhumation case with a pinned formation and measured specimen |
| `run_metamorphic_path` | Pressure, temperature, mineral stability margins and equilibrium phase amounts along the prescribed tectonic path |
| `reference_whole_rock_path` | Glen Roy measured XRF bulk reference and editable tectonic path |
| `run_whole_rock_path` | Coexisting phases, phase amounts, oxide balance and flagged transition regions for that bulk |
| `reference_metapelite_path` | Editable whole-rock assay, water and ferric-iron inputs, and P–T knots |
| `run_metapelite_path` | Offline Gibbs minimization for the supplied assay and path, with modes, compositions and oxide balances. The optional `equilibrium_model` selects the archived v1 or portable v2 solver. |
| `simulate_calcite` | A deterministic 81-frame run with model ID, inputs, dissolved species and residual |
| `inspect_calcite` | Cell vectors in ångströms and fractional and Cartesian atom coordinates |

The server responds to MCP initialization, notifications and tool calls. Current releases negotiate protocol versions 2025-03-26, 2025-06-18 and 2025-11-25 for the implemented subset. [MCP stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

The pack tools use the same saved configuration as the app, or the paths explicitly provided in `MANTLUME_ATLAS_PACKS`. Restart the server after changing those paths. The plate and subsurface tools require the installed pack ID and version. Paper evidence requires the packs named by the saved project. [Offline Atlas Packs](Atlas-Packs.md) · [Plate reconstruction](Plate-Reconstruction.md) · [Paper evidence](Research-Papers.md)

For AI-assisted modelling, ask the harness to retrieve `reference_experiment`, inspect the site with `inspect_atlas_packs`, and propose explicit values before calling `run_calcite_experiment`. The tool takes an `experiment` object. Compare each case's process, inventory residual and input provenance. Save the same request for manual replay in the app or CLI. [Experiment fields and examples](Scenario-Experiments.md)

For a metamorphic path, pass the object from `reference_metamorphic_path` as `experiment` to `run_metamorphic_path`. Keep the same formation and sample when testing a new burial rate or geotherm. For another site, identify an exact polygon and record its source with the measured mineral mode. [Metamorphic path fields](Scenario-Experiments.md#formation-bound-metamorphic-path)

Use `reference_whole_rock_path` and `run_whole_rock_path` to compare Glen Roy assemblages across burial or temperature histories. The reference identifies one measured bulk and its calculation grid. Each result indicates its supporting equilibrium points and any ambiguous boundary frames. [Whole-rock path](Scenario-Experiments.md#glen-roy-whole-rock-assemblages)

Call `reference_metapelite_path` for an editable request and pass it as `experiment` to `run_metapelite_path`. Supply the original assay citation and water and iron provenance. Save the result's embedded `request` to replay the calculation in the app or CLI. [Imported-assay workflow](Scenario-Experiments.md#calculate-equilibrium-for-your-own-whole-rock-assay)

## Codex and Claude Code

From a terminal, substitute your actual executable path. These commands register a local server in the client’s configuration.

```sh
codex mcp add telludeck -- /absolute/path/to/telludeck mcp
claude mcp add --transport stdio telludeck -- /absolute/path/to/telludeck mcp
```

Sign in through your own harness. Codex CLI can use the associated ChatGPT plan. Claude Code can use an eligible Claude subscription. An existing `ANTHROPIC_API_KEY` takes precedence in Claude Code, so check its login status if you intend to use subscription allowances. TelluDeck runs as a local MCP server and requires no inference credentials. [Codex with ChatGPT](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) · [Codex MCP](https://learn.chatgpt.com/docs/extend/mcp?surface=cli) · [Claude subscription](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-max-or-ultra-plan) · [Claude Code MCP](https://code.claude.com/docs/en/mcp)

## OpenCode

For OpenCode v2, add a local entry under `mcp.servers` in its configuration.

```json
{
  "mcp": {
    "servers": {
      "mantlume": {
        "type": "local",
        "command": ["/absolute/path/to/mantlume", "mcp"],
        "protocol": "legacy"
      }
    }
  }
}
```

Inference credentials, quotas and billing follow the provider selected in OpenCode. Use the matching configuration reference for an older OpenCode client. [OpenCode MCP settings](https://opencode.ai/docs/mcp-servers/) · [OpenCode provider documentation](https://opencode.ai/docs/providers/)

## Antigravity and other harnesses

An Antigravity client with stdio MCP support can start the same process using its MCP configuration. The generic MCP client entry supplies the executable as `command` and `["mcp"]` as `args`. A `dsh` client can use the same interface if it supports local stdio MCP. This alpha verifies the protocol round trip directly. Individual client versions and dsh integration remain to be verified. [Antigravity MCP](https://antigravity.google/docs/mcp)

For scripts and harnesses without MCP, run `telludeck sources`, `telludeck samples FILE.csv` or `telludeck simulate --input INPUT.json --output RESULT.json`. The CLI is also the path for saving project files from an automation step. [Output reference](Exports.md)

Call `reference_metabasite_path` for the Acebuches example. Pass `{"bulk_reference":"eastern-himalaya-16lzwx2"}` to select the independent capsule series. Submit the returned request as the `experiment` argument to `run_metabasite_path`. [Capsule benchmark and modeled limits](Metabasite.md#independent-16lzwx2-garnet-amphibolite-benchmark)
