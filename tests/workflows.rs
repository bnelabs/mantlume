use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "palikoi-workflows-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create scratch directory: {error}"),
            }
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_palikoi"));
        command
            .current_dir(&self.0)
            .env("PALIKOI_ATLAS_PACKS", &self.0)
            .env("PALIKOI_REFERENCE_DATA", "");
        command
    }

    fn cli(&self, arguments: &[&str]) -> String {
        let result = self.command().args(arguments).output().unwrap();
        assert!(
            result.status.success(),
            "{arguments:?}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    }

    fn mcp(&self) -> Mcp {
        self.mcp_for(&self.0)
    }

    fn mcp_for(&self, pack: &Path) -> Mcp {
        let mut child = self
            .command()
            .env("PALIKOI_ATLAS_PACKS", pack)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Mcp {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Mcp {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    child: Child,
}

impl Mcp {
    fn exchange(&mut self, method: &str, params: &str) -> String {
        writeln!(
            self.input,
            r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#
        )
        .unwrap();
        let mut response = String::new();
        assert_ne!(self.output.read_line(&mut response).unwrap(), 0, "{method}");
        response
    }

    fn call(&mut self, name: &str, arguments: &str) -> String {
        self.exchange(
            "tools/call",
            &format!(r#"{{"name":"{name}","arguments":{arguments}}}"#),
        )
    }

    fn finish(mut self) {
        drop(self.input);
        assert!(self.child.wait().unwrap().success());
    }
}

fn json_string(text: &str) -> String {
    format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
            .replace('\t', "\\t")
    )
}

fn assert_tool_result(reply: &str, expected: &str) {
    let expected = expected.trim();
    assert!(
        reply.contains(&format!(r#""structuredContent":{expected}"#)),
        "{reply}"
    );
    assert!(
        reply.contains(&format!(
            r#""text":{},"type":"text""#,
            json_string(expected)
        )),
        "{reply}"
    );
}

fn scientific_round_trip(
    scratch: &Scratch,
    mcp: &mut Mcp,
    command: &[&str],
    tool: &str,
    argument: &str,
    input: &str,
) -> String {
    fs::write(scratch.0.join("input.json"), input).unwrap();
    let mut arguments = command.to_vec();
    arguments.push("input.json");
    let output = scratch.cli(&arguments);
    let single_line = input.lines().collect::<String>();
    let reply = mcp.call(tool, &format!(r#"{{"{argument}":{single_line}}}"#));
    assert_tool_result(&reply, &output);
    output
}

#[test]
fn research_workflows_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();
    let init = mcp.exchange("initialize", r#"{"protocolVersion":"2025-11-25"}"#);
    assert!(init.contains(r#""protocolVersion":"2025-11-25""#), "{init}");
    let cases: &[(&[&str], &str, &str, &str)] = &[
        (
            &["geochron", "weighted"],
            "run_geochron_summary",
            include_str!("../examples/geochron-weighted.json"),
            "geochronology-weighted-mean/v1",
        ),
        (
            &["geochron", "luhf"],
            "run_luhf_evolution",
            include_str!("../examples/geochron-luhf.json"),
            "geochronology-luhf-evolution/v1",
        ),
        (
            &["uq", "sobol"],
            "run_sobol_sensitivity",
            r#"{"source":"Synthetic sensitivity control","seed":42,"base_samples":64,
                "bootstrap_replicates":0,"model":{"kind":"weighted-sum","coefficients":[1,2]},
                "parameters":[{"name":"x","minimum":0,"maximum":1},{"name":"y","minimum":0,"maximum":1}]}"#,
            "palikoi-study-sensitivity-suite/1",
        ),
        (
            &["diffusion", "closure"],
            "run_dodson_closure",
            r#"{"kinetics":{"preset":"harrison-hornblende-ar"},"radius_um":80,"cooling_rate_k_myr":5}"#,
            "dodson-closure/v1",
        ),
        (
            &["aqueous", "speciate"],
            "run_aqueous_speciation",
            r#"{"source":"PHREEQC freshwater control","activity_model":"wateq-b-dot",
                "temperature_c":25,"totals_mol_kgw":{"Ca":0.001,"C":0.002,"Na":0.002,"Cl":0.002},
                "boundary":{"kind":"closed-dic"}}"#,
            "aqueous-speciation-charge-balanced/v1",
        ),
        (
            &["stratigraphy", "backstrip"],
            "run_basin_backstripping",
            include_str!("../examples/iodp313-m0027a-backstrip.json"),
            "palikoi-basin-backstripping/1",
        ),
        (
            &["tectonics", "seismicity"],
            "run_seismic_catalog_statistics",
            r#"{"source":"USGS ComCat calendar 2025","catalog":"bundled-comcat-2025",
                "magnitude_type":"mixed-as-reported","bin_width":0.1}"#,
            "palikoi-seismic-catalog-statistics/1",
        ),
        (
            &["geomorph", "drainage"],
            "run_terrain_drainage",
            r#"{"source":"Synthetic drainage control","width":3,"height":3,"dx_m":10,"dy_m":10,
                "elevation_m":[3,3,3,2,2,2,1,1,1],"channel_area_m2":100,
                "reference_area_m2":100,"concavity":0.45}"#,
            "palikoi-terrain-drainage/1",
        ),
        (
            &["planetary", "csfd"],
            "run_crater_chronology",
            include_str!("../examples/apollo15-crater-counts.json"),
            "palikoi-crater-size-frequency-age/1",
        ),
        (
            &["crystal", "xrd"],
            "run_powder_xrd",
            r#"{"source":"Bundled calcite crystal","use_bundled_calcite":true,
                "wavelength_angstrom":1.5406,"maximum_index":8,
                "two_theta_min_deg":10,"two_theta_max_deg":70}"#,
            "palikoi-cif-powder-xrd/1",
        ),
        (
            &["spectra", "mgm"],
            "fit_modified_gaussian_spectrum",
            include_str!("fixtures/supercam-dourbes-mgm.json"),
            "palikoi-modified-gaussian-spectrum/1",
        ),
    ];
    for &(command, tool, input, format) in cases {
        let output = scientific_round_trip(&scratch, &mut mcp, command, tool, "request", input);
        assert!(
            output.contains(&format!(r#""format":"{format}""#)),
            "{output}"
        );
    }
    mcp.finish();
}

#[test]
fn both_live_gibbs_bases_and_emulator_fallback_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();
    for (format, calibration, digest) in [
        (
            "palikoi-metabasite-gibbs/1",
            include_str!("fixtures/synthetic-mb-gibbs-calibration.json"),
            "cee67babe56da2e914f7779f8203704c9a34376e4c16947c2a2b9dcb2d66f44a",
        ),
        (
            "palikoi-igneous-gibbs/1",
            include_str!("fixtures/synthetic-ig-gibbs-calibration.json"),
            "6edfe36d785e49aa4422dbd6e33db65eb0572c6622253169e24b865fe2a2eeb1",
        ),
    ] {
        let input = format!(
            r#"{{"format":"{format}","source":"Synthetic pure-phase balance control",
                "calibration":{calibration},"calibration_sha256":"{digest}",
                "bulk_wt_percent":{{"SiO2":60,"Al2O3":38,"H2O":2}},
                "waypoints":[{{"pressure_gpa":0.6,"temperature_c":650}}]}}"#
        );
        let exact = scientific_round_trip(
            &scratch,
            &mut mcp,
            &["experiment"],
            "run_live_gibbs",
            "experiment",
            &input,
        );
        assert!(exact.contains(&format!(r#""calibration_sha256":"{digest}""#)));
        let fallback = scientific_round_trip(
            &scratch,
            &mut mcp,
            &["magma", "emulate"],
            "run_gibbs_emulator",
            "request",
            &format!(r#"{{"exact":{input},"maximum_phase_fraction_error":0.01}}"#),
        );
        assert!(fallback.contains(r#""evaluator":"exact-fallback""#));
        assert!(fallback.contains(r#""reason":"no-weights-supplied""#));
        for result in [exact, fallback] {
            assert!(
                result.contains(r#""fraction_in_equilibrium":0.6"#),
                "{result}"
            );
        }
    }
    mcp.finish();
}

#[test]
#[ignore = "requires the extracted reference packs and a saved coupled control project"]
fn approved_hypotheses_match_cli_mcp_and_paper_evidence() {
    let scratch = Scratch::new();
    let project_path =
        std::env::var("PALIKOI_HYPOTHESIS_CONTROL_PROJECT").expect("set a pinned coupled project");
    let shared_packs =
        std::env::var_os("PALIKOI_HYPOTHESIS_CONTROL_PACKS").expect("set the pinned study packs");
    let project: String = fs::read_to_string(&project_path)
        .unwrap()
        .lines()
        .map(str::trim)
        .collect();
    let suite: String = r#"{
      "format":"palikoi-hypothesis-suite/1",
      "question":"Does the predicted quartz assemblage persist when fluids are retained?",
      "hypotheses":[
        {"id":"baseline","statement":"Use the baseline history.","changes":{}},
        {"id":"closed-fluid","statement":"Keep the modeled fluid.","changes":{"fluid_rate_per_myr":0}}
      ],
      "validation":[
        {"id":"synthetic-presence","kind":"presence","source":"Synthetic workflow control","phase":"q","present":true},
        {"id":"synthetic-mode","kind":"mode-wt-percent","source":"Synthetic workflow control","phase":"q","observed":30,"sigma":2}
      ]
    }"#
    .lines()
    .map(str::trim)
    .collect();
    fs::write(scratch.0.join("suite.json"), &suite).unwrap();
    let wrapped = |args: &[&str]| {
        let mut command = scratch.command();
        command
            .env("PALIKOI_ATLAS_PACKS", &shared_packs)
            .env_remove("PALIKOI_REFERENCE_DATA");
        let result = command.args(args).output().unwrap();
        assert!(
            result.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let preview = wrapped(&["study", "preview-suite", &project_path, "suite.json"]);
    fs::write(scratch.0.join("preview.json"), &preview).unwrap();
    let (_, digest) = preview.split_once(r#""plan_sha256":""#).unwrap();
    let digest = digest.split('"').next().unwrap();
    let receipt = wrapped(&["study", "execute", &project_path, "preview.json", digest]);
    fs::write(scratch.0.join("comparison.json"), &receipt).unwrap();
    assert_eq!(wrapped(&["study", "replay", "comparison.json"]), receipt);
    let paper = wrapped(&["study", "export-paper", "comparison.json"]);
    assert!(paper.contains(r#""hypothesis_comparison_sha256":"#));
    let mut child = scratch
        .command()
        .env("PALIKOI_ATLAS_PACKS", &shared_packs)
        .env_remove("PALIKOI_REFERENCE_DATA")
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut mcp = Mcp {
        input: child.stdin.take().unwrap(),
        output: BufReader::new(child.stdout.take().unwrap()),
        child,
    };
    assert_tool_result(
        &mcp.call(
            "preview_study_run",
            &format!(r#"{{"project":{project},"suite":{suite}}}"#),
        ),
        &preview,
    );
    let plan = preview
        .strip_prefix(r#"{"plan":"#)
        .unwrap()
        .rsplit_once(r#","plan_sha256":"#)
        .unwrap()
        .0;
    assert_tool_result(
        &mcp.call(
            "execute_study_run",
            &format!(r#"{{"project":{project},"plan":{plan},"approved_plan_sha256":"{digest}"}}"#),
        ),
        &receipt,
    );
    let request = format!(r#"{{"receipt":{}}}"#, receipt.trim());
    assert_tool_result(&mcp.call("replay_study_run", &request), &receipt);
    mcp.finish();
}

fn vector(path: &Path, attributes: &str, coordinates: &[(f64, f64)]) {
    let mut bytes = b"MTLV001\n".to_vec();
    for value in [1_u32, 1, 0, attributes.len() as u32, 1] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(attributes.as_bytes());
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend((coordinates.len() as u32).to_le_bytes());
    for &(longitude, latitude) in coordinates {
        bytes.extend(longitude.to_le_bytes());
        bytes.extend(latitude.to_le_bytes());
    }
    fs::write(path, bytes).unwrap();
}

fn fixture_layer(id: &str, kind: &str, source_url: &str, extra: &str) -> String {
    format!(
        r#"{{"id":"{id}","title":"{id}","kind":"{kind}","file":"{id}.bin","source":"Synthetic test fixture","source_url":"{source_url}","source_crs":"east-positive degrees","license":"Apache-2.0","coverage":"Synthetic local area","scale":"Synthetic","description":"Workflow test control"{extra}}}"#
    )
}

fn manifest(title: &str) -> String {
    let layer = |id, kind, extra| fixture_layer(id, kind, "https://example.invalid", extra);
    let formation = layer("formation", "polygons", "");
    let samples = layer("assays", "points", r#","record_schema":"mantlume-assay/1""#);
    let grid = layer(
        "terrain",
        "grid",
        r#","bounds_east_degrees":[-1,-1,1,1],"units":"m","datum":"Synthetic sphere","quantity":"surface-elevation""#,
    );
    format!(
        r#"{{"format":"mantlume-atlas/1","id":"synthetic-pack","title":"{title}","version":"1.0.0","body":"Moon","coordinates":"geographic-east-positive","layers":[{formation},{samples},{grid}]}}"#
    )
}

fn write_pack(scratch: &Scratch) {
    fs::write(
        scratch.0.join("manifest.json"),
        manifest("Synthetic survey"),
    )
    .unwrap();
    vector(
        &scratch.0.join("formation.bin"),
        r#"{"label":"Synthetic formation","code":"F","publisher_id":18446744073709551615}"#,
        &[
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
            (-1.0, -1.0),
        ],
    );
    vector(
        &scratch.0.join("assays.bin"),
        r#"{"assay":{"format":"mantlume-assay/1","sample_id":"S1","source":"Synthetic test fixture","analysis_method":"Synthetic","uncertainty":{"status":"Synthetic"},"measurements":{"kind":"trace-elements","units":"ppm","values":{"La":1}}}}"#,
        &[(0.0, 0.0)],
    );
    let mut grid = b"MTLG001\n".to_vec();
    grid.extend(2_u32.to_le_bytes());
    grid.extend(2_u32.to_le_bytes());
    for value in [10_i16, 20, 30, 40] {
        grid.extend(value.to_le_bytes());
    }
    fs::write(scratch.0.join("terrain.bin"), grid).unwrap();
}

const SETUP: &str = r#"{
    "format":"mantlume-project-setup/1","title":"Synthetic pinned study","body":"Moon",
    "assay":{"pack":"synthetic-pack","version":"1.0.0","layer":"assays","feature_id":1,"sample_id":"S1"},
    "formation":{"pack":"synthetic-pack","version":"1.0.0","layer":"formation","feature_id":1,"unit_code":"F"},
    "experiment":{"format":"mantlume-trace-petrology/1",
        "partition_data":[{"id":"synthetic","mineral":"synthetic","source":"Synthetic test fixture","coefficients":{"La":0.2}}],
        "cases":[{"name":"Synthetic control","process":"batch-melting","melt_fraction":0.1,"modes":[{"partition":"synthetic","mass_fraction":1}]}]
    }
}"#;

#[test]
fn cli_and_mcp_replay_the_same_pinned_project() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    fs::write(scratch.0.join("setup.json"), SETUP).unwrap();
    scratch.cli(&["project", "save", "setup.json", "saved.json"]);
    scratch.cli(&["project", "migrate", "saved.json", "migrated.json"]);
    let replay = scratch.cli(&["project", "open", "saved.json"]);
    assert_eq!(scratch.cli(&["project", "open", "migrated.json"]), replay);
    let assays = scratch.cli(&["project", "assays"]);
    let verify = scratch.cli(&["atlas", "verify", "."]);
    let profile = scratch.cli(&[
        "atlas", "profile", ".", "terrain", "0", "-0.5", "0", "0.5", "4",
    ]);
    let help = scratch.cli(&["project", "export-paper", "--help"]);
    assert!(help.contains("--radius-km"));
    assert!(!help.contains("export-transect"));
    let saved = fs::read_to_string(scratch.0.join("saved.json")).unwrap();
    assert!(saved.contains("18446744073709551615"));

    let request = format!(r#"{{"project":{}}}"#, replay.trim());
    assert!(replay.len() > 2048);
    for protocol in ["2025-03-26", "2025-06-18", "2025-11-25"] {
        let mut mcp = scratch.mcp();
        let init = mcp.exchange(
            "initialize",
            &format!(r#"{{"protocolVersion":"{protocol}"}}"#),
        );
        assert!(init.contains(r#""resources":{}"#));
        assert!(init.contains(&format!(r#""protocolVersion":"{protocol}""#)));
        let tools = mcp.exchange("tools/list", "{}");
        assert_eq!(
            tools.contains(r#""outputSchema":"#),
            protocol != "2025-03-26"
        );
        assert_tool_result(&mcp.call("open_project", &request), &replay);
        assert_tool_result(&mcp.call("migrate_project", &request), &replay);
        mcp.finish();
    }
    let mut mcp = scratch.mcp();
    let paper = scratch.cli(&["project", "export-paper", "saved.json"]);
    assert_tool_result(&mcp.call("read_paper_evidence", &request), &paper);
    assert_tool_result(
        &mcp.call("list_project_assays", "{}"),
        &format!(r#"{{"assays":{}}}"#, assays.trim()),
    );
    assert_tool_result(
        &mcp.call(
            "verify_atlas_pack",
            r#"{"pack_id":"synthetic-pack","version":"1.0.0"}"#,
        ),
        &verify,
    );
    assert_tool_result(
        &mcp.call(
            "read_terrain_profile",
            r#"{"pack_id":"synthetic-pack","version":"1.0.0","layer":"terrain","start_latitude":0,"start_longitude":-0.5,"end_latitude":0,"end_longitude":0.5,"samples":4}"#,
        ),
        &format!(r#"{{"csv":{}}}"#, json_string(&profile)),
    );
    let reply = mcp.exchange("resources/read", r#"{"uri":"palikoi://examples/calcite"}"#);
    assert!(reply.contains("application/json"));
    assert!(reply.contains("palikoi://examples/calcite"));
    mcp.finish();
}

#[test]
fn mcp_recovers_after_a_manifest_is_changed_or_repaired() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    let mut mcp = scratch.mcp();
    let file = scratch.0.join("manifest.json");
    assert!(
        mcp.call("list_atlas_packs", "{}")
            .contains("Synthetic survey")
    );
    fs::write(&file, "invalid JSON").unwrap();
    assert!(
        mcp.call("list_atlas_packs", "{}")
            .contains(r#""isError":true"#)
    );
    fs::write(&file, manifest("Updated synthetic survey")).unwrap();
    assert!(
        mcp.call("list_atlas_packs", "{}")
            .contains("Updated synthetic survey")
    );
    mcp.finish();
}

#[test]
fn a_running_mcp_session_rechecks_both_pinned_rotation_files() {
    let scratch = Scratch::new();
    let poles = concat!(
        "sequence,moving_plate_id,fixed_plate_id,age_ma,pole_latitude_deg,pole_longitude_deg,angle_deg\n",
        "1,12,0,0,90,0,0\n1,12,0,1,90,0,60\n",
    );
    let routes = "moving_plate_id,first_slot,last_slot,sequence\n12,0,2,1\n";
    let rotation_files = [("poles.csv", poles), ("routes.csv", routes)];
    for (name, contents) in rotation_files {
        fs::write(scratch.0.join(name), contents).unwrap();
    }
    for age in [0, 1] {
        fs::write(
            scratch.0.join(format!("{age}.json")),
            format!(
                r#"{{"format":"mantlume-plate-topology/1","age_ma":{age},"anchor_plate_id":0,"polygons":[{{"kind":"plate","feature_id":"surface","feature_type":"gpml:TopologicalClosedPlateBoundary","plate_id":12,"rings":[[[0,0],[0,90],[90,0]]]}}],"segments":[]}}"#
            ),
        )
        .unwrap();
    }
    let pack = r#"{
        "format":"mantlume-atlas/1","id":"synthetic-plate","title":"Synthetic rotations",
        "version":"1.0.0","body":"Earth","coordinates":"geographic-east-positive","layers":[],
        "plate_model":{
            "format":"mantlume-plate-model/1","anchor_plate_id":0,
            "min_age_ma":0,"max_age_ma":1,"snapshot_interval_ma":1,"route_events_ma":[0,1],
            "coordinate_decimals":4,"source":"Synthetic test fixture",
            "source_url":"https://example.invalid","paper_url":"https://example.invalid",
            "license":"Apache-2.0","license_url":"https://www.apache.org/licenses/LICENSE-2.0",
            "frame":"Synthetic Earth","reference_engine":"Synthetic",
            "source_archive_sha256":"0000000000000000000000000000000000000000000000000000000000000000",
            "source_members_sha256":{"source":"0000000000000000000000000000000000000000000000000000000000000000"},
            "rotation_poles":{"file":"poles.csv","sha256":"a6d9f6111692200b3c9824f39220eec8adc19f0652cdb1796dd78cf86f21b5d2"},
            "rotation_routes":{"file":"routes.csv","sha256":"6ff73bd8305771b7c5d942aa392f936a1f881eb81cda0e780b0120e914ffcf61"},
            "snapshots":[
                {"age_ma":0,"file":"0.json","sha256":"7176834305dacfc59afff34aa2e10665238951191e2a78804fbd4afc805a3f3c"},
                {"age_ma":1,"file":"1.json","sha256":"3bea273ffe589fdaceecee929ae4939af4c7764cb3ca78f7e967e5cd73ef333e"}
            ]
        }
    }"#;
    fs::write(scratch.0.join("manifest.json"), pack).unwrap();
    let points = r#"[{"age_ma":0.5,"plate_id":12,"latitude":0,"longitude":0}]"#;
    fs::write(
        scratch.0.join("points.json"),
        format!(r#"{{"format":"mantlume-plate-point-request/1","points":{points}}}"#),
    )
    .unwrap();
    let expected = scratch.cli(&["atlas", "reconstruct", ".", "points.json"]);
    let topology = scratch.cli(&["atlas", "plate-topology", ".", "1", "--geometry"]);
    let arguments =
        format!(r#"{{"pack_id":"synthetic-plate","version":"1.0.0","points":{points}}}"#);
    let mut mcp = scratch.mcp();
    assert_tool_result(&mcp.call("reconstruct_plate_points", &arguments), &expected);
    assert_tool_result(
        &mcp.call(
            "read_plate_topology",
            r#"{"pack_id":"synthetic-plate","version":"1.0.0","age_ma":1,"include_geometry":true}"#,
        ),
        &topology,
    );
    for (name, contents) in rotation_files {
        let file = scratch.0.join(name);
        fs::write(&file, format!("{contents}\n")).unwrap();
        let reply = mcp.call("reconstruct_plate_points", &arguments);
        assert!(reply.contains(r#""isError":true"#), "{reply}");
        assert!(
            reply.contains(&format!(
                "Plate model file {name} differs from its SHA-256 pin."
            )),
            "{reply}"
        );
        fs::write(file, contents).unwrap();
        assert_tool_result(&mcp.call("reconstruct_plate_points", &arguments), &expected);
    }
    mcp.finish();
}

#[test]
fn inspecting_one_layer_keeps_other_payloads_lazy() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    fs::write(scratch.0.join("terrain.bin"), b"invalid grid").unwrap();
    assert!(scratch.cli(&["atlas", "list"]).contains("terrain"));
    let feature = scratch.cli(&["atlas", "feature", ".", "formation", "1"]);
    assert!(feature.contains("18446744073709551615"));
    let verify = scratch
        .command()
        .args(["atlas", "verify", "."])
        .output()
        .unwrap();
    assert!(!verify.status.success());
    assert!(
        String::from_utf8(verify.stderr)
            .unwrap()
            .contains("Layer terrain")
    );
}

#[test]
fn study_analyses_replay_in_the_cli_and_mcp() {
    let scratch = Scratch::new();
    let map = fixture_layer("map", "polygons", "https://example.invalid", "");
    let fossils = fixture_layer(
        "fossils",
        "points",
        "https://example.invalid",
        r#","record_schema":"mantlume-pbdb-collections/1""#,
    );
    let flux = fixture_layer(
        "flux",
        "points",
        "https://doi.org/10.5880/fidgeo.2024.014",
        "",
    );
    fs::write(
        scratch.0.join("manifest.json"),
        format!(
            r#"{{"format":"mantlume-atlas/1","id":"synthetic-earth","title":"Synthetic study","version":"1.0.0","body":"Earth","coordinates":"geographic-east-positive","layers":[{map},{fossils},{flux}]}}"#
        ),
    )
    .unwrap();
    vector(
        &scratch.0.join("map.bin"),
        r#"{"code":"F","original":{"age_range":{"older_ma":160,"younger_ma":150}}}"#,
        &[(-1., -1.), (1., -1.), (1., 1.), (-1., 1.), (-1., -1.)],
    );
    vector(
        &scratch.0.join("fossils.bin"),
        r#"{"original":{"collection_id":"col:1","age_range":{"older_ma":156,"younger_ma":145}}}"#,
        &[(0., 0.)],
    );
    vector(
        &scratch.0.join("flux.bin"),
        r#"{"original":{"ID":"S1","q":30,"q_uncertainty":3,"units":"mW/m²"}}"#,
        &[(0., 0.)],
    );
    let site = r#"{"body":"Earth","site":{"latitude":0,"longitude":0},"radius_km":1}"#;
    fs::write(scratch.0.join("site.json"), site).unwrap();
    let observations = scratch.cli(&["study", "read", "site.json"]);
    fs::write(scratch.0.join("observations.json"), &observations).unwrap();
    let mut mcp = scratch.mcp();
    assert_tool_result(&mcp.call("read_study_observations", site), &observations);
    for (assumptions, control) in [
        (
            r#"{"analysis":"stratigraphic-correlation","collection_id":"col:1","polygon_id":"F","horizon_age_ma":{"older_ma":155,"younger_ma":152},"source":"Synthetic horizon"}"#,
            r#""overlap_span_ma":3"#,
        ),
        (
            r#"{"analysis":"conductive-profile","record_id":"S1","conductivity_w_m_k":3,"surface_temperature_c":10,"depths_m":[0,1000,2000],"source":"Synthetic assumption"}"#,
            r#""depth_m":2000,"flux_uncertainty_temperature_c":2,"temperature_c":30"#,
        ),
    ] {
        fs::write(scratch.0.join("assumptions.json"), assumptions).unwrap();
        let analysis = scratch.cli(&["study", "analyze", "observations.json", "assumptions.json"]);
        assert!(analysis.contains(control), "{analysis}");
        fs::write(scratch.0.join("analysis.json"), &analysis).unwrap();
        assert_eq!(scratch.cli(&["study", "replay", "analysis.json"]), analysis);
        let arguments = format!(
            r#"{{"observations":{},"assumptions":{assumptions}}}"#,
            observations.trim(),
        );
        assert_tool_result(
            &mcp.call("analyze_study_observations", &arguments),
            &analysis,
        );
        let receipt = format!(r#"{{"receipt":{}}}"#, analysis.trim());
        assert_tool_result(&mcp.call("replay_study_run", &receipt), &analysis);
    }
    mcp.finish();
}

#[test]
fn subsurface_sections_match_the_cli_and_mcp() {
    let scratch = Scratch::new();
    scratch.cli(&["atlas", "install-iodp313", "boreholes"]);
    let section = scratch.cli(&[
        "atlas",
        "subsurface",
        "boreholes",
        "borehole-logs",
        "39.634101",
        "-73.621691",
        "39.519508",
        "-73.413208",
        "1000",
    ]);
    for hole in ["313-M0027A", "313-M0028A", "313-M0029A"] {
        assert!(section.contains(hole));
    }
    let mut mcp = scratch.mcp_for(&scratch.0.join("boreholes"));
    assert_tool_result(
        &mcp.call(
            "read_subsurface_section",
            r#"{"pack_id":"earth-iodp313-new-jersey","version":"1.0.0","layer":"borehole-logs","start_latitude":39.634101,"start_longitude":-73.621691,"end_latitude":39.519508,"end_longitude":-73.413208,"max_offset_m":1000}"#,
        ),
        &section,
    );
    mcp.finish();
}
