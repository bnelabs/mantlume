# Agent integration

Palikoi provides a local MCP server over stdio. The server reads newline-delimited JSON-RPC on stdin and writes protocol messages to stdout. It uses bundled data, with no calls to remote services. Download or build the app first and use the absolute path to its executable. In the packaged app the executable is `Palikoi.app/Contents/MacOS/palikoi`.

## Tools

Geochronology exposes `run_geochron_summary`, `compare_age_distributions`, `run_upb_concordia` and `run_luhf_evolution`. Use `resources/list` for the four editable `palikoi://examples/geochron-*` inputs. The local uncertainty tools are `run_sobol_sensitivity`, `run_forward_derivatives` and `run_bayesian_inversion`. These tools take a `request` object as listed in `tools/list`. [Geochronology](Geochronology.md) · [Sensitivity and inversion](Methods.md#sensitivity-and-inversion)

For a competing-hypothesis study, pass the saved project and `suite` to `preview_study_run`. Approve the returned `plan_sha256` to execute the same plan. `replay_study_run` rechecks the resulting comparison against its source pins. [Study workflow](Study-Workspace.md#competing-hypotheses)

`run_coupled_cooling_ages` takes a saved `project` and an `observations` object. Its receipt can also be checked with `replay_study_run`. The lithospheric strength workflow uses `run_lithospheric_yield_strength` with a `request` containing a cited heat-flow value, layers and optional earthquake catalog. [Coupled cooling ages](Thermochronology.md) · [Yield strength](Geophysics-and-Tectonics.md)

The read-only research tools also expose `run_garnet_diffusion_geospeedometry`, `run_epma_thermobarometry`, `run_magma_decompression`, `run_easy_ro_history`, `run_basin_backstripping`, `run_okada_dislocation`, `fit_modified_gaussian_spectrum` and `run_gibbs_emulator`. Each accepts a `request` matching the CLI model input. Pack-bound calculations resolve the same manifest and layer pins as the CLI. A failed coverage gate routes the Gibbs request to the exact evaluator and records the reason. Changed weight bytes produce a digest error. [Optional emulator](Methods.md#optional-gibbs-emulator)

| Tool | Result |
| --- | --- |
| `list_sources` | Machine-readable source links and bundle scope |
| `list_atlas_packs` | Declared layers and provenance for registered offline source packs |
| `verify_atlas_pack` | Verify all layers and report feature or sample counts for a registered pack ID and version, matching `atlas verify` |
| `read_terrain_profile` | The same geodesic terrain samples and source-pinned CSV as `atlas profile` |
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
| `preview_study_run` | Prepare the bound assay, selected sensitivity parameter, proposed value, units and approval digest |
| `execute_study_run` | Recheck the user-approved plan and run a separate, cited sensitivity |
| `replay_study_run` | Rebuild a study observation report or the verified model comparison from a saved receipt |
| `analyze_study_observations` | Recheck pinned study evidence and calculate a Dorset correlation or Balfour conductive profile |
| `list_project_assays` | The assay list from `project assays` under `assays` |
| `open_project` | Offline verification and calculation for a supplied project, matching `project open` |
| `migrate_project` | Verified pack-pinned copy of a supplied project, matching `project migrate` |
| `export_project_transect` | Replayed trajectory, phase or component CSV for a supplied coupled project |
| `read_paper_evidence` | Replay a saved project and return the content-pinned project, citations, equations, CSV tables and installed observations within `radius_km` of the study site |
| `inspect_atlas_packs` | Exact source polygon records and available grid or nearby-feature results at a coordinate |
| `read_atlas_feature` | Original attributes for one vector feature by `pack_id`, `version`, `layer` and numeric `feature_id`, matching `palikoi atlas feature` |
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
| `sample_phase_diagram` | P–T sections with water and ferric iron sensitivities, using the rectangular grid by default or the adaptive quadtree when `adaptive` is true |
| `run_coupled_transect` | The same calculation as `palikoi experiment` for a bound coupled request, with optional v3 heat and garnet-core ledgers |
| `reference_metabasite_path` | Editable path for a pinned amphibolite benchmark |
| `run_metabasite_path` | Evaluate a pinned or locally prepared amphibolite equilibrium grid with phases, compositions and coverage limits. [Metabasite workflow](Metabasite.md) |
| `simulate_calcite` | A deterministic 81-frame run with model ID, inputs, dissolved species and residual |
| `inspect_calcite` | Cell vectors in ångströms and fractional and Cartesian atom coordinates |
| `extract_external_data` | Delegate bounded NetCDF-4/HDF5, Parquet, DuckDB, SQL, XLSX, SQLite, GeoPackage, Shapefile, PostgreSQL or multi-band/projected GeoTIFF extraction to `palikoi-ingest` |
| `fetch_remote_dataset` | Preview a remote HTTPS capture plan (`plan_sha256`) and execute chunked/paginated capture up to 256 MiB once `approve_sha256` matches |
| `run_calibration_attribution` | Quantify water, redox-buffer (`FMQ`/`NNO`/`HM`), bulk-domain, and minor-oxide residual attributions for `acebuches`, `lascar`, `whetstone`, or `redox-equilibrium` |
| `run_nested_sampling` | Compute seeded ellipsoidal nested sampling marginal evidence (`log_z ± log_z_sigma`), information `H`, effective prior volume, and pairwise Bayes factors (`two_ln_b10`) |
| `run_joint_inversion` | Couple equilibrium petrology, Dodson thermochronology, and 2D thermal-gravity observables on shared crustal parameters with MCMC (`R-hat`, `ESS`, `WAIC`, `delta_waic`) and `log_z` |
| `analyze_structural_fabric` | Project Schmidt/Wulff stereonets and compute Bingham eigenvalues, cylindrical fold $\pi$/$\beta$ axes, Vollmer $P/G/R$, Fisher mean, and Kamb contours (`stereonet_svg`) |
| `invert_paleostress` | Invert single- or multi-phase Angelier/Bott reduced stress tensors from slickenlines and resolve 3D fault normal/shear stress, $T_s$, $T_d$, and `mohr_svg` |
| `restore_cross_section` | Evaluate 2D cross-section bed-length conservation, Epard–Groshong detachment depth, loose-line spread, and geometric impossibility flags (`svg`) |
| `analyze_stable_isotopes` | Convert VSMOW/VPDB scales, evaluate cited mineral–water/mineral–mineral fractionations, Rayleigh vs. closed distillation, Taylor water–rock exchange, and $\Delta_{47}$ clumped thermometry |
| `run_radiogenic_isotopes` | Calculate initial Sr–Nd–Pb ratios, $\varepsilon_{\mathrm{Nd}}(t)$, CHUR/$T_{\mathrm{DM}}$ model ages, Stacey–Kramers Pb evolution, binary hyperbolic mixing, and DePaolo isotopic AFC |
| `run_york_isochron` | Run exact York (2004) correlated-error isochron regression (slope, intercept, MSWD, Model-1/3 intervals, and Rb–Sr/Sm–Nd/Lu–Hf/Pb–Pb ages with `isochron_svg`) |
| `run_cosmogenic_exposure` | Compute Lal (1991) / Stone (2000) $^{10}\mathrm{Be}$/$^{26}\mathrm{Al}$ production scaling, spallation/muon depth attenuation, exposure ages, steady erosion, and burial banana diagrams |
| `analyze_seismic_catalog` | Compute Gutenberg–Richter MaxC/GFT completeness $M_c$, Aki–Utsu $b$-value MLE, Shi–Bolt & bootstrap uncertainties, and `fmd_svg` |
| `decompose_moment_tensor` | Decompose USE/NED moment tensors into ISO/CLVD/DC percentages, $M_0$/$M_w$, $P/B/T$ axes, nodal planes, and `beachball_svg` |
| `analyze_crustal_seismology` | Calculate 1D layered crustal P/S travel times (`Pg`/`Pn`), Wadati $V_p/V_s$ regression, and Zhu–Kanamori $H$–$\kappa$ receiver-function stacking (`hk_svg`) |
| `invert_potential_field` | Run depth-weighted Tikhonov + IRLS 2D/2.5D gravity and magnetic susceptibility inversion with L-curve tradeoff selection (`inversion_svg`) |
| `invert_section_thermal` | Invert heterogeneous unit thermal conductivities and radiogenic heat productions across fit vs. holdout IHFC stations (`thermal_inv_svg`) |
| `analyze_gnss_strain` | Calculate 2D Delaunay triangle and distance-weighted Shen GNSS velocity-gradient strain tensors and principal axes (`strain_svg`) |
| `invert_okada_slip` | Invert bounded Okada rectangular fault slip from 3-component GNSS displacement fields with moment magnitude and reduced $\chi^2$ (`slip_svg`) |
| `simulate_groundwater_2d` | Solve 2D heterogeneous confined/unconfined groundwater flow with Dirichlet/Neumann/Cauchy BCs, analytical Theis verification, and RK2/RK4 capture zones (`flow2d_svg`) |
| `run_kinetic_reactive_transport` | Run 1D multi-species reactive transport with TST mineral kinetics, Gaines–Thomas/Vanselow cation exchange, and Davies/EDH/Pitzer comparison (`transport_svg`) |
| `analyze_paleomag_demag` | Compute Zijderveld orthogonal projections and Kirschvink (1980) anchored/unanchored PCA fits with MAD and DANG (`zijderveld_svg`) |
| `analyze_paleomag_directions` | Compute Fisher (1953) stats, McElhinny & Tauxe bootstrap fold tests, reversal tests, VGP/paleolatitude, and EarthByte 3.0 APWP overlays (`fold_test_svg`, `paleolatitude_svg`) |
| `build_implicit_model_3d` | Build 3D Hermite cokriged potential-field geological models with faults and Marching Tetrahedra JSON/OBJ/glTF isosurfaces (`model_svg`) |
| `slice_implicit_model_3d` | Extract oblique 2D cross-section horizons and `interpreted_units` polygons from a 3D implicit model (`slice_svg`) |
| `run_geostatistics_3d` | Run 3D directional variography, ordinary/block kriging, and deterministic seeded SGS (`P10`/`P50`/`P90`, exceedance probabilities, `krige3d_svg`) |
| `audit_study_consistency` | Audit cross-disciplinary physical consistency across P–T, thermochronology, gravity/restoration, paleomag/APWP, isotopes, faults/seismicity, geochronology, thermal, geodesy, and QA (`palikoi-consistency-audit/1`) |
| `verify_saved_bundle` | Verify SHA-256 digests and offline deterministic replay of saved receipts, evidence JSONs, or paper/pack directories (`palikoi-bundle-verification/1`) |

The server negotiates protocol versions 2025-03-26, 2025-06-18 and 2025-11-25. On all three versions, successful tool calls return the complete result in `structuredContent` and as serialized JSON in `content[0].text`, even for large results. The June and November versions advertise an object `outputSchema` for each tool. Versioned scientific documents carry their own format and model identifiers inside that object. Failed tool calls return diagnostic text and set `isError`. The server caps each request at 64 MiB and resumes at the next line after a malformed or oversized message. [MCP stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) · [MCP tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)

Use `resources/list` to discover `palikoi://sources`, `palikoi://packs` and the editable JSON cases under `palikoi://examples/`. Tool annotations identify offline inspection and calculation. The Study execution tool checks the explicit approval digest. [MCP resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources) · [Study approvals](Study-Workspace.md)

The pack tools read the app's saved configuration or the explicit `PALIKOI_ATLAS_PACKS` override. Connected sessions pick up saved registrations and changed files. Use `verify_atlas_pack` for payload validation. An environment override is inherited when a process starts, so launch a new session to change that override. Pack-specific tools require the installed pack ID and version. Project tools use the packs pinned by the supplied document. [Offline Atlas Packs](Atlas-Packs.md) · [Plate reconstruction](Plate-Reconstruction.md) · [Paper evidence](Research-Papers.md)

For AI-assisted modelling, ask the harness to retrieve `reference_experiment`, inspect the site with `inspect_atlas_packs`, and propose explicit values before calling `run_calcite_experiment`. The tool takes an `experiment` object. Compare each case's process, inventory residual and input provenance. Save the same request for manual replay in the app or CLI. [Experiment fields and examples](Scenario-Experiments.md)

For a metamorphic path, pass the object from `reference_metamorphic_path` as `experiment` to `run_metamorphic_path`. Keep the same formation and sample when testing a new burial rate or geotherm. For another site, identify an exact polygon and record its source with the measured mineral mode. [Metamorphic path fields](Scenario-Experiments.md#formation-bound-metamorphic-path)

Use `reference_whole_rock_path` and `run_whole_rock_path` to compare Glen Roy assemblages across burial or temperature histories. The reference identifies one measured bulk and its calculation grid. Each result indicates its supporting equilibrium points and any ambiguous boundary frames. [Whole-rock path](Scenario-Experiments.md#glen-roy-whole-rock-assemblages)

Call `reference_metapelite_path` for an editable request and pass it as `experiment` to `run_metapelite_path`. Supply the original assay citation and water and iron provenance. Save the result's embedded `request` to replay the calculation in the app or CLI. [Imported-assay workflow](Scenario-Experiments.md#calculate-equilibrium-for-your-own-whole-rock-assay)

The same metapelite request works as `experiment` in `sample_phase_diagram`. For a coupled transect, start from `simulation.request` in a saved project. Pass that complete request as `experiment` to `run_coupled_transect`. Select the applicable inputs before running it. [Phase diagram methods](Methods.md#sampled-pressuretemperature-diagrams) · [Coupled heat and fractionation inputs](Coupled-Transect.md#optional-heat-exchange-and-garnet-fractionation)

## Workflow prompts and dynamic resources

List prompts with `prompts/list` and retrieve a selected workflow with `prompts/get`. The four prompts cover ingestion and audit, discrepancy diagnosis, cross-section construction and manuscript preparation. Each accepts an optional `target` string.

`resources/templates/list` advertises `palikoi://packs/{pack_id}/{version}`, `palikoi://features/{pack_id}/{layer}/{feature_id}` and `palikoi://examples/{name}`. A feature URI requires a single installed edition of the named pack. Use the feature tool for explicit version selection when two editions are installed.

Long-running tool calls accept a string or integer `params._meta.progressToken`. Progress notifications mark the start of calculation and when the result is ready. The ordinary tool response retains the full structured and text payloads. [MCP prompts](https://modelcontextprotocol.io/specification/2025-11-25/server/prompts) · [Resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources) · [Progress](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress)

`diagnose_reference_residuals` accepts the same request as `palikoi research diagnose`. It runs a pinned capsule or field control and reports the residuals, analytical bounds, sensitivity comparisons and unresolved terms. The section tools accept installed fault traces and optional pinned heat-flow calibration. [Scientific methods](Frontier-Methods.md)

## Research assistant requests

Click **AI** in the top bar (or press `⌘⇧A` / open **Study → Assistant**) in the macOS app to connect your own AI model directly without external companions:

- **Cloud APIs (Bring Your Own Key):** Built-in profiles for **OpenAI** (`https://api.openai.com/v1`), **Anthropic Claude** (`https://api.anthropic.com/v1/messages`), **Google Gemini** (`https://generativelanguage.googleapis.com/v1beta/openai`), **OpenRouter**, or any **Custom OpenAI-compatible HTTPS** endpoint. Paste your API key directly in the masked **API key** field (stored locally in `ai-credentials.json` with `0600` permissions, never in plain text preferences) or supply it via `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, or `OPENROUTER_API_KEY`.
- **Local loopback AI servers (no key required):** Built-in profiles for **Ollama** (`http://127.0.0.1:11434/v1`), **LM Studio** (`http://127.0.0.1:1234/v1`), **llama.cpp** (`http://127.0.0.1:8080/v1`), and **vLLM** (`http://127.0.0.1:8000/v1`).
- **1-click MCP setup:** Click **Copy MCP config** inside the AI panel to copy the ready-to-paste `mcpServers.palikoi` JSON block for Claude Desktop, Cursor, Codex, or Antigravity.

The panel previews the exact destination URL and JSON payload (`palikoi-assistant-request-preview/1`) before sending. For optional CLI/companion scripting, `palikoi-paper` also exposes `preview-study` and `ask-study`. [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat) · [Anthropic Messages API](https://docs.anthropic.com/en/api/messages) · [Gemini compatibility](https://ai.google.dev/gemini-api/docs/openai)

```sh
palikoi-paper preview-study ENDPOINT MODEL --key-env ENV_NAME < CONTEXT.json
palikoi-paper ask-study ENDPOINT MODEL --key-env ENV_NAME --approve SHA256 < CONTEXT.json
```

Omit `--key-env` for loopback. Use `palikoi-assistant-context/2` for reviewed requests. Preview returns the destination, exact outgoing body, byte count and approval digest. The reply records cited records and prompt, request and reply digests. The deterministic local action preview verifies the selected inputs again before execution. [Study actions](Study-Workspace.md#research-assistant)

## Codex and Claude Code

From a terminal, substitute your actual executable path. These commands register a local server in the client’s configuration.

```sh
codex mcp add palikoi -- /absolute/path/to/palikoi mcp
claude mcp add --transport stdio palikoi -- /absolute/path/to/palikoi mcp
```

Sign in through your own harness. Codex CLI can use the associated ChatGPT plan. Claude Code can use an eligible Claude subscription. An existing `ANTHROPIC_API_KEY` takes precedence in Claude Code, so check its login status if you intend to use subscription allowances. Palikoi runs as a local MCP server and requires no inference credentials. [Codex with ChatGPT](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) · [Codex MCP](https://learn.chatgpt.com/docs/extend/mcp?surface=cli) · [Claude subscription](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-max-or-ultra-plan) · [Claude Code MCP](https://code.claude.com/docs/en/mcp)

## OpenCode

For OpenCode v2, add a local entry under `mcp.servers` in its configuration.

```json
{
  "mcp": {
    "servers": {
      "palikoi": {
        "type": "local",
        "command": ["/absolute/path/to/palikoi", "mcp"],
        "protocol": "legacy"
      }
    }
  }
}
```

Inference credentials, quotas and billing follow the provider selected in OpenCode. Use the matching configuration reference for an older OpenCode client. [OpenCode MCP settings](https://opencode.ai/docs/mcp-servers/) · [OpenCode provider documentation](https://opencode.ai/docs/providers/)

## Antigravity and other harnesses

An Antigravity client with stdio MCP support can start the same process using its MCP configuration. The generic MCP client entry supplies the executable as `command` and `["mcp"]` as `args`. A `dsh` client can use the same interface if it supports local stdio MCP. This alpha verifies the protocol round trip directly. Individual client versions and dsh integration remain to be verified. [Antigravity MCP](https://antigravity.google/docs/mcp)

For scripts and harnesses without MCP, run `palikoi sources`, `palikoi samples FILE.csv` or `palikoi simulate --input INPUT.json --output RESULT.json`. The CLI is also the path for saving project files from an automation step. [Output reference](Exports.md)

Call `reference_metabasite_path` for the Acebuches example. Pass `{"bulk_reference":"eastern-himalaya-16lzwx2"}` to select the independent capsule series. Submit the returned request as the `experiment` argument to `run_metabasite_path`. [Capsule benchmark and modeled limits](Metabasite.md#independent-16lzwx2-garnet-amphibolite-benchmark)
