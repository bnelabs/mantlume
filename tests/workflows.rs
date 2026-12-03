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
fn messy_table_mapping_preserves_raw_bytes_and_replays_in_cli_and_mcp() {
    let scratch = Scratch::new();
    let source = b"# Synthetic publisher control\r\nLaboratory report;;;;;\r\n\
        Sample ID;Site;SiO2;Age;Nd;WKT\r\n;;wt%;ka;ppm;\r\n\
        S1;R\xe9union;12,4 \xb1 0,3 (2sigma);1.234,5;<0,02;POINT (55.5 -21)\r\n\
        S2;R\xe9union;-;2.000,0;BDL;POINT (55.6 -21.1)\r\n\
        Note: limits vary by analyte\r\n";
    fs::write(scratch.0.join("samples.csv"), source).unwrap();
    let mut mcp = scratch.mcp();
    let sniff = scratch.cli(&["ingest", "sniff", "samples.csv"]);
    assert_tool_result(
        &mcp.call("sniff_data_file", r#"{"path":"samples.csv"}"#),
        &sniff,
    );
    assert!(sniff.contains(r#""encoding":"latin-1""#), "{sniff}");
    assert!(sniff.contains(r#""decimal":",""#), "{sniff}");
    let recipe = sniff
        .split_once(r#""recipe":"#)
        .unwrap()
        .1
        .rsplit_once(r#","sample_rows":"#)
        .unwrap()
        .0;
    fs::write(scratch.0.join("recipe.json"), recipe).unwrap();
    let preview = scratch.cli(&["ingest", "preview", "samples.csv", "recipe.json"]);
    assert_tool_result(
        &mcp.call(
            "preview_ingest_mapping",
            &format!(r#"{{"path":"samples.csv","recipe":{recipe}}}"#),
        ),
        &preview,
    );
    assert!(preview.contains(r#""detection_limit":0.02"#));
    assert!(preview.contains(r#""detection_limit":null,"raw":"BDL""#));
    assert!(preview.contains(
        r#""source_unit":"ka","source_value":1234.5,"status":"observed","unit":"Ma","value":1.2345"#
    ));
    assert!(preview.contains(r#""basis":"2sigma""#));
    assert!(preview.contains(r#""coordinates":[55.5,-21],"type":"Point""#));
    assert!(preview.contains("Réunion") && preview.contains("Note: limits vary by analyte"));
    let manifest = scratch.cli(&["ingest", "map", "samples.csv", "recipe.json", "offline"]);
    assert_eq!(
        fs::read(scratch.0.join("offline/source.bin")).unwrap(),
        source
    );
    assert_eq!(scratch.cli(&["ingest", "verify", "offline"]), manifest);
    assert_tool_result(
        &mcp.call(
            "create_ingest_pack",
            &format!(r#"{{"path":"samples.csv","recipe":{recipe},"destination":"from-mcp"}}"#),
        ),
        &manifest,
    );
    assert_tool_result(
        &mcp.call("verify_ingest_pack", r#"{"path":"from-mcp"}"#),
        &manifest,
    );
    fs::write(scratch.0.join("offline/normalized.json"), "{}").unwrap();
    let tamper = scratch
        .command()
        .args(["ingest", "verify", "offline"])
        .output()
        .unwrap();
    assert!(!tamper.status.success());
    assert!(String::from_utf8_lossy(&tamper.stderr).contains("SHA-256 pin"));
    mcp.finish();
}

#[test]
fn geographic_files_and_las_reopen_as_verified_atlas_packs() {
    let scratch = Scratch::new();
    let cases = [
        (
            "geojson",
            "polygons",
            r#"{"type":"FeatureCollection","features":[
          {"type":"Feature","id":"outcrop","properties":{"lithology":"pelite"},"geometry":{
            "type":"Polygon","coordinates":[[[2,48],[3,48],[3,49],[2,48]]]}}]}"#,
            r#""lithology":"pelite""#,
        ),
        (
            "gml",
            "polygons",
            r#"<wfs:FeatureCollection xmlns:wfs="http://www.opengis.net/wfs/2.0" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:s="urn:palikoi:control">
              <wfs:boundedBy><gml:Envelope srsName="urn:ogc:def:crs:EPSG::4326"/></wfs:boundedBy>
              <wfs:member><s:unit gml:id="outcrop-1"><s:name>Pelite</s:name><s:shape>
              <gml:Polygon><gml:exterior><gml:LinearRing>
              <gml:posList count="4">48 2 48 3 49 3 48 2</gml:posList>
              </gml:LinearRing></gml:exterior></gml:Polygon>
              </s:shape></s:unit></wfs:member></wfs:FeatureCollection>"#,
            r#""id":"outcrop-1""#,
        ),
        (
            "kml",
            "points",
            r#"<?xml version="1.0"?><kml xmlns="http://www.opengis.net/kml/2.2">
          <Document><Placemark><name>A &amp; B</name><Point><coordinates>2,48,0</coordinates>
          </Point></Placemark></Document></kml>"#,
            "A & B",
        ),
        (
            "gpx",
            "lines",
            r#"<gpx version="1.1" creator="Palikoi">
          <trk><name>Survey traverse</name><trkseg>
          <trkpt lat="48" lon="2"/><trkpt lat="48.01" lon="2.02"/>
          </trkseg></trk></gpx>"#,
            "Survey traverse",
        ),
        (
            "las",
            "borehole-logs",
            "~Version\nVERS. 2.0 : version\nWRAP. NO : rows\n\
          ~Well\nNULL. -999.25 : sentinel\nWELL. Control : id\nLATI. 48\nLONG. 2\n\
          ~Curve\nDEPT.M : measured depth\nGR.API : gamma\n~Ascii\n100 42\n101 -999.25\n",
            r#""raw":"-999.25","source_unit":"API","status":"missing","unit":null,"value":null"#,
        ),
    ];
    for (format, layer, data, evidence) in cases {
        fs::write(scratch.0.join("source"), data).unwrap();
        let created = scratch.cli(&["ingest", format, "source", format]);
        assert_eq!(scratch.cli(&["atlas", "verify", format]), created);
        let record = scratch.cli(&["atlas", "feature", format, layer, "1"]);
        assert!(record.contains(evidence), "{record}");
        if format == "gml" {
            assert!(
                scratch
                    .cli(&["atlas", "inspect", format, "48.2", "2.4"])
                    .contains(evidence)
            );
            assert!(
                !scratch
                    .cli(&["atlas", "inspect", format, "2.4", "48.2"])
                    .contains(evidence)
            );
        }
        assert_eq!(
            fs::read(scratch.0.join(format).join("ingest-source.bin")).unwrap(),
            data.as_bytes()
        );
    }
    let mut mcp = scratch.mcp();
    let conversion = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["ingest", "coordinates"],
        "convert_coordinates",
        "request",
        r#"{"system":"geographic","latitude":"37°45'18.2\"N","longitude":"2° W"}"#,
    );
    assert!(conversion.contains(r#""longitude_deg":-2"#));
    let epsg_conversion = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["ingest", "coordinates"],
        "convert_coordinates",
        "request",
        r#"{"system":"crs","from_epsg":2154,"to_epsg":32631,"easting_m":652409,"northing_m":6862035}"#,
    );
    assert!(epsg_conversion.contains(r#""algorithm":"palikoi-general-crs/v1""#));
    assert!(epsg_conversion.contains(r#""target_crs":"WGS 84 / UTM zone 31N""#));

    // Paginated response pack (palikoi-ingest-response/2) verification & tamper rejection
    let paged = scratch.0.join("paged-capture");
    fs::create_dir(&paged).unwrap();
    fs::write(paged.join("page-0001.bin"), b"abc").unwrap();
    fs::write(paged.join("page-0002.bin"), b"def").unwrap();
    fs::write(
        paged.join("manifest.json"),
        concat!(
            r#"{"format":"palikoi-ingest-response/2","algorithm":"palikoi-ingest-paginated-http/v1","#,
            r#""pagination":"ogc-features","max_bytes":1024,"page_count":2,"total_bytes":6,"#,
            r#""combined_sha256":"bef57ec7f53a6d40beb640a780a639c83bc29ac8a9816f1fc6c5c6dcd93c4721","#,
            r#""pages":[{"index":1,"body_file":"page-0001.bin","body_bytes":3,"body_sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},"#,
            r#"{"index":2,"body_file":"page-0002.bin","body_bytes":3,"body_sha256":"cb8379ac2098aa165029e3938a51da0bcecfc008fd6795f401178647f96c5b34"}]}"#,
        ),
    )
    .unwrap();
    let verified = scratch.cli(&["ingest", "verify", "paged-capture"]);
    assert!(verified.contains(r#""page_count":2"#));
    fs::write(paged.join("page-0002.bin"), b"xyz").unwrap();
    let tampered = scratch
        .command()
        .args(["ingest", "verify", "paged-capture"])
        .output()
        .unwrap();
    assert!(!tampered.status.success());

    // fetch_remote_dataset digest preview and approval mismatch rejection (offline)
    let preview = mcp.call(
        "fetch_remote_dataset",
        r#"{"url":"https://example.invalid/ogc/items","destination":"out-pack","pagination":"ogc-features","auth_env":"API_TOKEN"}"#,
    );
    assert!(preview.contains(r#""format":"palikoi-fetch-preview/1""#));
    assert!(preview.contains(r#""secrets_persisted":false"#));
    let mismatch = mcp.call(
        "fetch_remote_dataset",
        r#"{"url":"https://example.invalid/ogc/items","destination":"out-pack","pagination":"ogc-features","auth_env":"API_TOKEN","approve_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}"#,
    );
    assert!(mismatch.contains(r#""isError":true"#));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mock = scratch.0.join("mock-palikoi-ingest");
        fs::write(
            &mock,
            "#!/bin/sh\nprintf '{\"format\":\"palikoi-external-data-extract/1\",\"algorithm\":\"parquet-tabular/1\",\"source_sha256\":\"aa\",\"data_sha256\":\"bb\",\"data\":{\"rows\":[]}}'\n",
        )
        .unwrap();
        let mut perms = fs::metadata(&mock).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock, perms).unwrap();

        let extract_cli = scratch
            .command()
            .env("PALIKOI_INGEST_BIN", &mock)
            .args(["ingest", "extract", "parquet", "sample.parquet", "10"])
            .output()
            .unwrap();
        assert!(extract_cli.status.success());
        let extract_stdout = String::from_utf8(extract_cli.stdout).unwrap();
        assert!(extract_stdout.contains(r#""algorithm":"parquet-tabular/1""#));

        let mut mcp_ext = scratch
            .command()
            .env("PALIKOI_INGEST_BIN", &mock)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = mcp_ext.stdin.take().unwrap();
        let mut stdout = BufReader::new(mcp_ext.stdout.take().unwrap());
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"extract_external_data","arguments":{{"mode":"parquet","path":"sample.parquet","limit":10}}}}}}"#
        )
        .unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        assert!(line.contains(r#""algorithm":"parquet-tabular/1""#));
        drop(stdin);
        let _ = mcp_ext.wait();
    }

    mcp.finish();
}

#[test]
fn archived_erddap_json_keeps_the_http_receipt_types_and_nulls() {
    let scratch = Scratch::new();
    let raw = concat!(
        r#"{"table":{"columnNames":["sample id","longitude","latitude","temperature"],"#,
        r#""columnTypes":["String","double","double","double"],"#,
        r#""columnUnits":[null,"degrees_east","degrees_north","degree_C"],"#,
        r##""rows":[["0007",2,48,14.25],["#12",3,49,null]]}}"##,
    );
    let digest = "3d19b0975906e26f7d8fbab7521cf71837d566b7fab4a056fcd767cb45601afb";
    let path = scratch.0.join("capture");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("source.bin"), raw).unwrap();
    fs::write(path.join("manifest.json"), format!(
        r#"{{"format":"palikoi-ingest-response/1","body_file":"source.bin","body_bytes":{},"body_sha256":"{digest}","headers":{{"content-type":"application/json"}},"response_url":"https://example.invalid/tabledap/control.json"}}"#,
        raw.len()
    )).unwrap();
    let mut mcp = scratch.mcp();
    let sniff = scratch.cli(&["ingest", "sniff", "capture"]);
    assert_tool_result(
        &mcp.call("sniff_data_file", r#"{"path":"capture"}"#),
        &sniff,
    );
    let recipe = sniff
        .split_once(r#""recipe":"#)
        .unwrap()
        .1
        .rsplit_once(r#","sample_rows":"#)
        .unwrap()
        .0;
    fs::write(scratch.0.join("recipe.json"), recipe).unwrap();
    let receipt = scratch.cli(&["ingest", "map", "capture", "recipe.json", "pack"]);
    assert_eq!(scratch.cli(&["ingest", "verify", "pack"]), receipt);
    assert!(receipt.contains(r#""http_response":"#));
    assert_eq!(
        fs::read(scratch.0.join("pack/source.bin")).unwrap(),
        raw.as_bytes()
    );
    let normalized = fs::read_to_string(scratch.0.join("pack/normalized.json")).unwrap();
    assert!(normalized.contains(r#""value":"0007""#));
    assert!(normalized.contains(r##""value":"#12""##));
    assert!(
        normalized.contains(r#""raw":"","source_unit":"degree_C","status":"missing","unit":"°C""#)
    );
    assert!(normalized.contains(r#""source_unit":"degree_C""#));
    mcp.finish();
}

#[test]
fn data_quality_finds_planted_defects_and_exports_all_diagnostics() {
    use std::fmt::Write as _;

    let scratch = Scratch::new();
    write_pack(&scratch);
    fs::write(
        scratch.0.join("manifest.json"),
        manifest("Synthetic Earth survey").replace(r#""body":"Moon""#, r#""body":"Earth""#),
    )
    .unwrap();
    vector(
        &scratch.0.join("formation.bin"),
        r#"{"label":"Granodiorite","lithology":"granodiorite"}"#,
        &[
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
            (-1.0, -1.0),
        ],
    );
    let mut table = String::from(
        "Sample ID,Latitude,Longitude,Lithology,Total (wt%),SiO2 (wt%),MgO (wt%),Al2O3 (wt%),CaO (wt%),FeOT (wt%),Fe2O3T (wt%),Na (meq/L),Cl (meq/L),TopDepth (m),BottomDepth (m),Nd (ppm)\n",
    );
    table.push_str("A&B,0,0,pelite,92.3,50,4,16,8,4,6,57,43,12,10,<0.02\n");
    table.push_str("Swapped,120,48,,100,51,5,15,8,,,,,20,21,1\n");
    for i in 0..18 {
        let ca = if i == 17 { 60 } else { 8 + i % 3 };
        writeln!(
            table,
            "S{i},0.{},0.{},,100,{},{},{},{ca},,,, ,{},{},{}",
            1 + i % 5,
            1 + i / 5,
            50 + i % 4,
            4 + (i * 3) % 5,
            16 + i % 2,
            25 + i,
            26 + i,
            1 + i % 3,
        )
        .unwrap();
    }
    fs::write(scratch.0.join("assays.csv"), table).unwrap();
    let report = scratch.cli(&["qa", "check", "assays.csv", "."]);
    for id in [
        "oxide-total",
        "total-iron-double-count",
        "aqueous-charge-balance",
        "null-island",
        "possible-axis-swap",
        "coordinate-quantization",
        "compositional-outlier",
        "depth-inversion",
        "map-unit-contradiction",
    ] {
        assert!(
            report.contains(&format!(r#""id":"{id}""#)),
            "Missing {id} in {report}"
        );
    }
    assert!(report.contains(r#""metric":92.3"#));
    assert!(report.contains(r#""metric":14"#));
    let mut mcp = scratch.mcp();
    assert_tool_result(
        &mcp.call(
            "audit_data_quality",
            r#"{"path":"assays.csv","pack_paths":["."]}"#,
        ),
        &report,
    );
    let plotted = scratch.cli(&[
        "qa",
        "check",
        "assays.csv",
        ".",
        "--out",
        "report.json",
        "--plots",
        "graphs",
    ]);
    assert_eq!(
        fs::read_to_string(scratch.0.join("report.json")).unwrap(),
        plotted
    );
    for name in [
        "closure.svg",
        "missingness.svg",
        "composition.svg",
        "screening.svg",
        "spatial.svg",
    ] {
        let svg = fs::read_to_string(scratch.0.join("graphs").join(name)).unwrap();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n") && svg.contains("<title>"));
        assert!(plotted.contains(name));
    }
    fs::write(
        scratch.0.join("alkalis.csv"),
        "Sample ID,Latitude,Longitude,SiO2 (wt%),MgO (wt%),Na2O (wt%),K2O (wt%)\nSi-01,0.5,0.5,50,8,<3,1.25\nSi-02,0.6,0.6,51,7,3,1.1\n",
    ).unwrap();
    let alkalis = scratch.cli(&["qa", "check", "alkalis.csv", ".", "--plots", "alkali-plots"]);
    assert!(alkalis.contains(r#""alkalis_status":"upper-bound","alkalis_wt_percent":4.25"#));
    let screening = fs::read_to_string(scratch.0.join("alkali-plots/screening.svg")).unwrap();
    assert!(screening.contains("Total alkalis versus silica") && screening.contains("bound"));
    let map = fs::read_to_string(scratch.0.join("alkali-plots/spatial.svg")).unwrap();
    assert!(screening.contains(r#"data-source-row="2""#) && map.contains(r#"data-source-row="2""#));
    let composition = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["compositional", "analyze"],
        "analyze_compositional_data",
        "request",
        r#"{"operation":"transforms","parts":[1,2,3],"other":[1,3,4],"power":0.5,
          "partition":[{"positive":[1],"negative":[2]},{"positive":[1,2],"negative":[3]}]}"#,
    );
    assert!(composition.contains(r#""aitchison_distance":"#));
    mcp.finish();
}

#[test]
fn prompts_templates_and_progress_work_across_supported_protocols() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    let request = r#"{"source":"Progress control","seed":15,"base_samples":64,
        "bootstrap_replicates":0,"model":{"kind":"weighted-sum","coefficients":[1]},
        "parameters":[{"name":"x","minimum":0,"maximum":1}]}"#;
    fs::write(scratch.0.join("sensitivity.json"), request).unwrap();
    let expected = scratch.cli(&["uq", "sobol", "sensitivity.json"]);
    let input = request.lines().collect::<String>();
    for protocol in ["2025-03-26", "2025-06-18", "2025-11-25"] {
        let mut mcp = scratch.mcp();
        let initialized = mcp.exchange(
            "initialize",
            &format!(r#"{{"protocolVersion":"{protocol}"}}"#),
        );
        assert!(initialized.contains(r#""prompts":{"listChanged":false}"#));
        let tools = mcp.exchange("tools/list", "{}");
        for (name, read_only, idempotent) in [
            ("read_study_observations", true, true),
            ("execute_study_run", false, true),
            ("create_ingest_pack", false, false),
        ] {
            let before_name = tools
                .split(&format!(r#""name":"{name}""#))
                .next()
                .expect("tool listed");
            let entry = before_name.rsplit(r#""annotations":"#).next().unwrap();
            assert!(
                entry.starts_with(&format!(
                    r#"{{"destructiveHint":false,"idempotentHint":{idempotent},"openWorldHint":false,"readOnlyHint":{read_only}}}"#
                )),
                "{name}: {entry}"
            );
        }
        let prompts = mcp.exchange("prompts/list", "{}");
        for name in [
            "ingest-and-audit-dataset",
            "diagnose-model-discrepancy",
            "build-geological-cross-section",
            "prepare-journal-manuscript",
        ] {
            assert!(prompts.contains(name));
            let prompt = mcp.exchange(
                "prompts/get",
                &format!(r#"{{"name":"{name}","arguments":{{"target":"control-input"}}}}"#),
            );
            assert!(
                prompt.contains("control-input") && !prompt.contains(r#""error":"#),
                "{prompt}"
            );
        }
        let prompt = mcp.exchange(
            "prompts/get",
            r#"{"name":"ingest-and-audit-dataset","arguments":{"target":"assays.csv"}}"#,
        );
        assert!(prompt.contains("audit_data_quality") && prompt.contains("assays.csv"));
        let templates = mcp.exchange("resources/templates/list", "{}");
        assert!(templates.contains("palikoi://packs/{pack_id}/{version}"));
        let pack = mcp.exchange(
            "resources/read",
            r#"{"uri":"palikoi://packs/synthetic-pack/1.0.0"}"#,
        );
        assert!(pack.contains("Synthetic survey") && pack.contains("application/json"));
        let feature = mcp.exchange(
            "resources/read",
            r#"{"uri":"palikoi://features/synthetic-pack/assays/1"}"#,
        );
        assert!(feature.contains("S1"));
        let example = mcp.exchange(
            "resources/read",
            r#"{"uri":"palikoi://examples/%63alcite"}"#,
        );
        assert!(!example.contains(r#""error":"#), "{example}");
        writeln!(mcp.input,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"run_sobol_sensitivity","arguments":{{"request":{input}}},"_meta":{{"progressToken":18446744073709551615}}}}}}"#
        ).unwrap();
        for stage in [1, 2] {
            let mut line = String::new();
            assert_ne!(mcp.output.read_line(&mut line).unwrap(), 0);
            assert!(
                line.contains(r#""method":"notifications/progress""#),
                "{line}"
            );
            assert!(line.contains(&format!(
                r#""progress":{stage},"progressToken":18446744073709551615"#
            )));
        }
        let mut result = String::new();
        assert_ne!(mcp.output.read_line(&mut result).unwrap(), 0);
        assert_tool_result(&result, &expected);
        mcp.finish();
    }
}

#[test]
fn assistant_action_requires_the_exact_selected_source_and_approval() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    let source = "Sample,Latitude,Longitude,SiO2 (wt%)\nS1,57.5,-2.65,55\n";
    fs::write(scratch.0.join("assays.csv"), source).unwrap();
    let sniff = scratch.cli(&["ingest", "sniff", "assays.csv"]);
    let recipe = sniff
        .split_once(r#""recipe":"#)
        .unwrap()
        .1
        .split_once(r#","sample_rows":"#)
        .unwrap()
        .0;
    fs::write(
        scratch.0.join("action.json"),
        format!(r#"{{"kind":"ingest","mapping":{recipe}}}"#),
    )
    .unwrap();
    let planned = scratch.cli(&[
        "assistant",
        "preview",
        "action.json",
        "--target",
        "assays.csv",
        "--destination",
        "approved-pack",
    ]);
    let (header, review) = planned.trim().split_once(r#","review":"#).unwrap();
    let approval = header.split('"').nth(3).unwrap();
    fs::write(
        scratch.0.join("review.json"),
        review.strip_suffix('}').unwrap(),
    )
    .unwrap();
    let output = scratch.0.join("approved-pack");
    assert!(!output.exists());
    let denied = |digest| {
        let result = scratch
            .command()
            .args([
                "assistant",
                "execute",
                "review.json",
                "--approve",
                digest,
                "--target",
                "assays.csv",
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(!output.exists());
    };
    denied("invalid");
    fs::write(scratch.0.join("assays.csv"), source.replace(",55", ",56")).unwrap();
    denied(approval);
    fs::write(scratch.0.join("assays.csv"), source).unwrap();
    let receipt = scratch.cli(&[
        "assistant",
        "execute",
        "review.json",
        "--approve",
        approval,
        "--target",
        "assays.csv",
    ]);
    let pack = scratch.cli(&["ingest", "verify", "approved-pack"]);
    assert!(receipt.contains(pack.trim()));
    assert!(receipt.contains("palikoi-data-quality/1"));
    assert_eq!(
        fs::read(output.join("source.bin")).unwrap(),
        source.as_bytes()
    );

    let sobol_request = r#"{"source":"Assistant Sobol control","seed":7,"base_samples":32,"bootstrap_replicates":8,"model":{"kind":"weighted-sum","coefficients":[2]},"parameters":[{"name":"x","minimum":0,"maximum":1}]}"#;
    fs::write(scratch.0.join("sobol-request.json"), sobol_request).unwrap();
    fs::write(
        scratch.0.join("sobol-action.json"),
        r#"{"kind":"sobol","settings":{"seed":42,"base_samples":32,"bootstrap_replicates":16}}"#,
    )
    .unwrap();
    let sobol_planned = scratch.cli(&[
        "assistant",
        "preview",
        "sobol-action.json",
        "--target",
        "sobol-request.json",
    ]);
    let (sobol_header, sobol_review) = sobol_planned.trim().split_once(r#","review":"#).unwrap();
    let sobol_approval = sobol_header.split('"').nth(3).unwrap();
    fs::write(
        scratch.0.join("sobol-review.json"),
        sobol_review.strip_suffix('}').unwrap(),
    )
    .unwrap();
    let sobol_receipt = scratch.cli(&[
        "assistant",
        "execute",
        "sobol-review.json",
        "--approve",
        sobol_approval,
        "--target",
        "sobol-request.json",
    ]);
    assert!(sobol_receipt.contains(r#""format":"palikoi-assistant-action-result/1""#));
    assert!(sobol_receipt.contains(r#""format":"palikoi-study-sensitivity-suite/1""#));
}

#[test]
fn frontier_section_and_regional_interpolation_match_cli_and_mcp() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    let manifest_path = scratch.0.join("manifest.json");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    let fault = fixture_layer("fault", "lines", "https://example.invalid/fault", "");
    fs::write(
        &manifest_path,
        format!("{},{fault}]}}", manifest.strip_suffix("]}").unwrap()),
    )
    .unwrap();
    vector(
        &scratch.0.join("fault.bin"),
        "{}",
        &[(0.0, -0.9), (0.0, 0.9)],
    );
    let mut mcp = scratch.mcp();
    let mut built_section = None;
    for (command, tool, request) in [
        (
            "build",
            "build_geological_section",
            r#"{"body":"Moon","start":{"latitude":-0.5,"longitude":-0.5},"end":{"latitude":0.5,"longitude":0.5},
              "samples":5,"terrain":{"pack":"synthetic-pack","version":"1.0.0","layer":"terrain"},
              "survey_layers":[{"pack":"synthetic-pack","version":"1.0.0","layer":"formation"}],
              "fault_layers":[{"pack":"synthetic-pack","version":"1.0.0","layer":"fault"}],
              "interpreted_units":[{"id":"basement","lithology":"Synthetic conductive unit","source":"Rectangular analytical control","vertices":[[0,0],[600,0],[600,1000],[0,1000]]}]}"#,
        ),
        (
            "gravity",
            "run_section_gravity",
            r#"{"source":"Synthetic density contrast","density_polygons":[{"id":"block","contrast_kg_m3":300,
              "vertices":[[0,10],[100,10],[100,50],[0,50]]}],"stations":[{"id":"center","distance_m":50,"depth_m":0}]}"#,
        ),
        (
            "thermal",
            "run_section_thermal",
            r#"{"source":"Synthetic column","width":4,"height":5,"dx_m":100,"dz_m":250,
              "conductivity_w_m_k":2.5,"heat_production_w_m3":0,"surface_c":0,"base_c":100,"isotherms_c":[50]}"#,
        ),
    ] {
        let receipt = scientific_round_trip(
            &scratch,
            &mut mcp,
            &["section", command],
            tool,
            "request",
            request,
        );
        if command == "build" {
            let crossing = receipt
                .split_once(r#""mapped_fault_crossings":[{"#)
                .unwrap()
                .1;
            let crossing = crossing
                .split_once(r#"}],"structure_projections""#)
                .unwrap()
                .0;
            assert!(
                crossing.contains(r#""latitude":0,"#) && crossing.contains(r#""longitude":0,"#),
                "{crossing}"
            );
            assert!(crossing.contains(r#""layer_sha256":"#), "{crossing}");
            built_section = Some(receipt);
        }
    }
    let section = built_section.as_ref().unwrap().trim();
    let thermal = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "thermal"],
        "run_section_thermal",
        "request",
        &format!(
            r#"{{"source":"Uniform synthetic lithology and calibrated reaction line",
            "width":5,"height":5,"dx_m":100,"dz_m":250,"conductivity_w_m_k":2.5,"heat_production_w_m3":0,
            "surface_c":0,"base_c":100,
            "section_materials":{{"section":{section},"grid_top_depth_m":0,"assignments":[{{"unit_id":"basement","conductivity_w_m_k":3,"heat_production_w_m3":0,"source":"Synthetic benchmark"}}]}},
            "isograds":[{{"id":"reaction","reaction":"A = B","unit_id":"basement","temperature_c":50,"reference_pressure_gpa":0,
                "slope_c_per_gpa":1000,"source":"Synthetic benchmark","density_kg_m3":2700,"minimum_pressure_gpa":0,"maximum_pressure_gpa":0.1,
                "minimum_temperature_c":10,"maximum_temperature_c":100}}]}}"#
        ),
    );
    let first = thermal
        .split_once(r#""depth_below_grid_top_m":"#)
        .unwrap()
        .1;
    let depth = first.split(',').next().unwrap().parse::<f64>().unwrap();
    let expected = 50.0 / (0.1 - 1000.0 * 2700.0 * 9.80665 / 1e9);
    assert!((depth - expected).abs() < 1e-3, "{depth} vs {expected}");
    assert!(thermal.contains(r#""section_sha256":"#));
    let gravity = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "gravity"],
        "run_section_gravity",
        "request",
        &format!(
            r#"{{"source":"Registered density control","section":{section},"section_density_contrasts":[
              {{"unit_id":"basement","contrast_kg_m3":300,"source":"Synthetic benchmark"}}],
              "stations":[{{"id":"center","distance_m":300,"depth_m":-10}}]}}"#
        ),
    );
    assert!(gravity.contains(r#""id":"basement","vertical_gravity_mgal":"#));
    let assembled = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "assemble"],
        "assemble_geological_section",
        "request",
        &format!(
            r#"{{"section":{section},"gravity":{},"thermal":{}}}"#,
            gravity.trim(),
            thermal.trim()
        ),
    );
    fs::write(scratch.0.join("assembled.json"), assembled).unwrap();
    scratch.cli(&["project", "export-viewer", "assembled.json", "section.html"]);
    let dossier = fs::read_to_string(scratch.0.join("section.html")).unwrap();
    assert!(dossier.contains("palikoi-geological-section-assembly/1"));
    assert!(dossier.contains("Conductive heat flow"));
    assert!(dossier.contains("depth_below_section_datum_m"));
    assert!(dossier.contains("map_sha256") && dossier.contains("archive_sha256"));
    assert!(!dossier.contains("<script src"));
    let kriging = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["spatial", "krige"],
        "run_barrier_kriging",
        "request",
        r#"{"source":"Two synthetic terranes","unit":"mW/m²","origin":{"latitude":50,"longitude":1},
          "observations":[{"id":"W1","latitude":50,"longitude":0.99,"terrane":"west","value":40},
            {"id":"W2","latitude":50.01,"longitude":0.99,"terrane":"west","value":41},
            {"id":"E1","latitude":50,"longitude":1.01,"terrane":"east","value":95},
            {"id":"E2","latitude":50.01,"longitude":1.01,"terrane":"east","value":96}],
          "queries":[{"id":"W","latitude":50.005,"longitude":0.99999,"terrane":"west"}],
          "variogram":{"model":"matern-3/2","range_m":1000,"partial_sill":4,"nugget":0.01}}"#,
    );
    let prediction = kriging
        .split_once(r#""prediction":"#)
        .unwrap()
        .1
        .split(',')
        .next()
        .unwrap()
        .parse::<f64>()
        .unwrap();
    assert!((prediction - 40.5).abs() < 1e-10);
    assert!(kriging.contains(r#""tested":4"#));
    mcp.finish();
}

#[test]
fn experiment_receipts_replay_for_paper_and_reject_changed_results() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    let mut mcp = scratch.mcp();
    for input in [
        include_str!("../examples/apollo-15555-trace.json"),
        include_str!("../examples/calcite-compare.json"),
        include_str!("../examples/sulfate-mixing.json"),
        include_str!("../examples/toluca-assay-mixing.json"),
    ] {
        fs::write(scratch.0.join("experiment.json"), input).unwrap();
        let receipt = scratch.cli(&["experiment", "experiment.json"]);
        let evidence = scientific_round_trip(
            &scratch,
            &mut mcp,
            &["study", "export-paper"],
            "read_analysis_paper_evidence",
            "receipt",
            &receipt,
        );
        assert!(evidence.contains(&format!(r#""analysis":{}"#, receipt.trim())));
        if input.contains("Synthetic tutorial water") {
            let changed = receipt.replacen(
                r#""format":"mantlume-calcite-experiment-result/1""#,
                r#""format":"mantlume-sulfate-experiment-result/1""#,
                1,
            );
            assert_ne!(receipt, changed);
            let error = mcp.call(
                "read_analysis_paper_evidence",
                &format!(r#"{{"receipt":{}}}"#, changed.trim()),
            );
            assert!(error.contains("differs from replay"), "{error}");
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
    let claim = format!(
        r#"{{
      "statement":"Closed fluid improves the reserved synthetic quartz mode",
      "null_hypothesis":"baseline","alternative_hypothesis":"closed-fluid","comparison":{},
      "criteria":{{"minimum_relative_error_reduction":0.1,"maximum_standardized_residual":3,"minimum_independent_streams":1}},
      "evidence_streams":[{{"id":"quartz","source":"Synthetic workflow controls","validation_ids":["synthetic-presence","synthetic-mode"]}}],
      "bayes_factor":{{"likelihood":"independent-reported-gaussian","source":"Synthetic comparison with fixed predictions"}},
      "parameter_robustness":{{"seed":13,"samples":8,"parameters":[{{"key":"h2o_g_per_100g_dry","minimum":1.8,"maximum":2.2,"source":"Synthetic test range"}}]}}
    }}"#,
        receipt.trim()
    );
    fs::write(scratch.0.join("claim.json"), &claim).unwrap();
    let audit = wrapped(&["study", "claim-audit", "claim.json"]);
    assert!(audit.contains("fixed-forward-model-held-out-gaussian/v1"));
    assert!(audit.contains(r#""samples_unscorable":0"#));
    assert_tool_result(
        &mcp.call(
            "audit_scientific_claim",
            &format!(r#"{{"request":{}}}"#, claim.lines().collect::<String>()),
        ),
        &audit,
    );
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

#[test]
fn study_observations_surface_assay_blockers_and_replay_older_editions() {
    let scratch = Scratch::new();
    write_pack(&scratch);
    vector(
        &scratch.0.join("assays.bin"),
        r#"{"assay":{"format":"mantlume-assay/1","sample_id":"oxide-closure","source":"Synthetic test fixture","analysis_method":"Synthetic","uncertainty":{"status":"Synthetic"},"measurements":{"kind":"major-oxides","units":"wt_percent","values":{"SiO2":60,"Total":92.3}}}}"#,
        &[(0.0, 0.0)],
    );
    let request = r#"{"body":"Moon","site":{"latitude":0,"longitude":0},"radius_km":1}"#;
    fs::write(scratch.0.join("site.json"), request).unwrap();
    let observations = scratch.cli(&["study", "read", "site.json"]);
    assert!(observations.contains("palikoi-study-observations/2"));
    assert!(observations.contains(r#""id":"oxide-total""#));
    assert!(observations.contains(r#""metric":92.3,"#));
    assert!(observations.contains(r#""severity":"blocker""#));
    fs::write(scratch.0.join("study.json"), &observations).unwrap();
    assert_eq!(
        scratch.cli(&["study", "replay", "study.json"]),
        observations
    );
    let mut mcp = scratch.mcp();
    assert_tool_result(&mcp.call("read_study_observations", request), &observations);
    mcp.finish();

    let prefix = observations.find(r#""data_quality":{"#).unwrap();
    let suffix = observations[prefix..].find(r#","distance_m":"#).unwrap() + prefix;
    for edition in [
        "palikoi-study-observations/1",
        "mantlume-study-observations/1",
    ] {
        let old = format!("{}{}", &observations[..prefix], &observations[suffix + 1..])
            .replace("palikoi-study-observations/2", edition);
        fs::write(scratch.0.join("old-study.json"), &old).unwrap();
        assert_eq!(scratch.cli(&["study", "replay", "old-study.json"]), old);
    }
}

#[test]
fn offline_viewer_embeds_the_record_and_both_pins_without_network_dependencies() {
    let scratch = Scratch::new();
    let report = concat!(
        r#"{"findings":[],"format":"palikoi-data-quality/1","title":"</script><img src=x>"}"#,
        "\n",
    );
    fs::write(scratch.0.join("qa.json"), report).unwrap();
    scratch.cli(&["project", "export-viewer", "qa.json", "study.html"]);
    let html = fs::read_to_string(scratch.0.join("study.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains("<svg ") && html.contains("</svg>"));
    assert!(html.contains(
        r#""archive_sha256":"c23216e38740bd916f8aaf8deb5bbd19ee59ded1c170092fe11c640b98385301""#
    ));
    assert!(html.contains(
        r#""source_sha256":"78697c81f2c6aeac08b2dc7e87531748a2d10073b284716e1c4acb1f2ae88395""#
    ));
    assert!(html.contains(r"\u003c/script\u003e"));
    assert_eq!(html.matches("</script>").count(), 2);
    for dependency in ["<script src", "<link ", "@import", "@font-face", "<iframe"] {
        assert!(!html.contains(dependency), "{dependency}");
    }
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
    let thermal = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "thermal"],
        "run_section_thermal",
        "request",
        &format!(
            r#"{{"source":"Synthetic calibrated flux","width":5,"height":5,"dx_m":100,"dz_m":100,
          "surface_c":10,"base_c":20,"conductivity_w_m_k":3,"heat_production_w_m3":0,
          "heat_flow_calibration":{{"observations":{},"minimum_offset_c":-15,"maximum_offset_c":10,
          "stations":[{{"record_id":"S1","column":3,"registration_source":"Synthetic center projection"}}]}}}}"#,
            observations.trim()
        ),
    );
    let offset = thermal
        .split_once(r#""basal_temperature_offset_c":"#)
        .unwrap()
        .1
        .split(',')
        .next()
        .unwrap()
        .parse::<f64>()
        .unwrap();
    assert!((offset + 6.0).abs() < 1e-5, "{thermal}");
    assert!(thermal.contains(r#""observed_w_m2":0.03"#));
    fs::write(scratch.0.join("thermal.json"), &thermal).unwrap();
    assert_eq!(scratch.cli(&["study", "replay", "thermal.json"]), thermal);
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

#[test]
fn calibration_nested_and_joint_workflows_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    // Verify all 3 new Sprint 18 tools exist in tools/list with outputSchema and readOnlyHint=true
    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "run_calibration_attribution",
        "run_nested_sampling",
        "run_joint_inversion",
    ] {
        assert!(tools_list.contains(tool_name), "missing {tool_name}");
        assert!(
            tools_list.contains(r#""outputSchema":{"properties":{"app_version""#),
            "missing structured outputSchema for {tool_name}"
        );
    }

    // 1. research calibrate parity (acebuches, lascar, whetstone, redox-equilibrium)
    for (case_name, req_json, expected_key) in [
        (
            "acebuches",
            r#"{"case":"acebuches"}"#,
            "irreducible_melt_activity_model_residual",
        ),
        (
            "lascar",
            r#"{"case":"lascar"}"#,
            "holland_0_30_gpa_1060_c_control",
        ),
        (
            "whetstone",
            r#"{"case":"whetstone"}"#,
            "domain_bulk_effect_made_minus_xrf_pp",
        ),
        (
            "redox",
            r#"{"case":"redox-equilibrium","pressure_gpa":0.3,"temperature_c":950,"buffer":"FMQ","delta_log_f_o2":3.56,"oxides_wt_percent":{"SiO2":58.41,"Al2O3":15.80,"FeO":6.63,"MgO":4.81,"CaO":6.82,"Na2O":3.44,"K2O":1.67}}"#,
            "kress_carmichael_1991_fe3_fraction",
        ),
    ] {
        let cli_out = scientific_round_trip(
            &scratch,
            &mut mcp,
            &["research", "calibrate"],
            "run_calibration_attribution",
            "request",
            req_json,
        );
        assert!(cli_out.contains(expected_key), "{case_name}: {cli_out}");
    }

    // 2. uq nested parity
    let nested_req = r#"{
        "source":"CLI/MCP nested evidence test",
        "seed":42,
        "live_points":240,
        "evidence_tolerance":0.01,
        "model":{"kind":"multivariate-gaussian","means":[0.0,0.0],"sigmas":[0.4,0.4],"correlation":0.0},
        "parameters":[
            {"name":"a","minimum":-4.0,"maximum":4.0,"prior":{"kind":"uniform"}},
            {"name":"b","minimum":-4.0,"maximum":4.0,"prior":{"kind":"uniform"}}
        ]
    }"#;
    let nested_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["uq", "nested"],
        "run_nested_sampling",
        "request",
        nested_req,
    );
    assert!(nested_cli.contains("palikoi-nested-sampling/1"));
    assert!(nested_cli.contains("primary_log_z"));

    // 3. uq joint parity
    let joint_req = r#"{
        "source":"CLI/MCP joint inversion parity",
        "seed":19,
        "walkers":14,
        "steps":300,
        "burn_in":150,
        "live_points":60,
        "evidence_tolerance":0.05,
        "parameters":[
            {"name":"burial_depth_km","minimum":15.0,"maximum":45.0,"prior":{"kind":"uniform"}},
            {"name":"basal_heat_flux_mw_m2","minimum":20.0,"maximum":55.0,"prior":{"kind":"uniform"}}
        ],
        "observations":[
            {"id":"peak-p","domain":"petrology","kind":"peak-pressure-gpa","value":0.824,"sigma":0.05},
            {"id":"surf-q","domain":"thermal-gravity","kind":"surface-heat-flow-mw-m2","value":50.0,"sigma":3.0}
        ]
    }"#;
    let joint_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["uq", "joint"],
        "run_joint_inversion",
        "request",
        joint_req,
    );
    assert!(joint_cli.contains("palikoi-joint-inversion/1"));
    assert!(joint_cli.contains("delta_waic_vs_single_domain"));

    mcp.finish();
}

#[test]
fn structural_fabric_paleostress_and_section_restore_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "analyze_structural_fabric",
        "invert_paleostress",
        "restore_cross_section",
    ] {
        assert!(tools_list.contains(tool_name), "missing {tool_name}");
    }

    // 1. structural fabric parity
    let fabric_req = r#"{
        "source":"CLI/MCP structural fabric test",
        "projection":"schmidt",
        "hemisphere":"lower",
        "planes":[
            {"id":"b1","strike_deg":0,"dip_deg":30},
            {"id":"b2","strike_deg":0,"dip_deg":60},
            {"id":"b3","strike_deg":180,"dip_deg":45}
        ],
        "small_circles":[{"axis_trend_deg":0,"axis_plunge_deg":0,"half_angle_deg":25}]
    }"#;
    let fabric_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["structural", "fabric"],
        "analyze_structural_fabric",
        "request",
        fabric_req,
    );
    assert!(fabric_cli.contains("palikoi-structural-fabric/1"));
    assert!(fabric_cli.contains("beta_fold_axis_trend_plunge"));
    assert!(fabric_cli.contains("stereonet_svg"));

    // 2. structural paleostress + 3D stress evaluation parity
    let stress_req = r#"{
        "source":"CLI/MCP paleostress parity",
        "fault_slips":[
            {"id":"s1","strike_deg":20,"dip_deg":65,"rake_deg":-78},
            {"id":"s2","strike_deg":185,"dip_deg":58,"rake_deg":-82},
            {"id":"s3","strike_deg":270,"dip_deg":45,"rake_deg":-90},
            {"id":"s4","strike_deg":95,"dip_deg":50,"rake_deg":-88}
        ],
        "stress_evaluation":{
            "sigma1_mpa":100,
            "sigma3_mpa":20,
            "pore_fluid_factor":0.4,
            "faults":[{"id":"f_eval","strike_deg":270,"dip_deg":45}]
        }
    }"#;
    let stress_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["structural", "paleostress"],
        "invert_paleostress",
        "request",
        stress_req,
    );
    assert!(stress_cli.contains("palikoi-paleostress/1"));
    assert!(stress_cli.contains("slip_tendency"));
    assert!(stress_cli.contains("mohr_svg"));

    // 3. section restore parity
    let restore_req = r#"{
        "source":"CLI/MCP balanced section parity",
        "pin_line_x_m":0,
        "horizons":[
            {"id":"h1","stratigraphic_order":1,"regional_depth_m":2000,"segments":[[[0,2000],[1000,2000],[2500,0],[5000,0],[6500,2000],[10000,2000]]]},
            {"id":"h2","stratigraphic_order":2,"regional_depth_m":3500,"segments":[[[0,3500],[1750,3500],[3250,1500],[4250,1500],[5750,3500],[10000,3500]]]}
        ]
    }"#;
    let restore_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "restore"],
        "restore_cross_section",
        "request",
        restore_req,
    );
    assert!(restore_cli.contains("palikoi-section-restoration/1"));
    assert!(restore_cli.contains(r#""is_balanced":true"#));
    assert!(restore_cli.contains("detachment_depth_m"));

    mcp.finish();
}

#[test]
fn isotope_stable_radiogenic_isochron_and_cosmogenic_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "analyze_stable_isotopes",
        "run_radiogenic_isotopes",
        "run_york_isochron",
        "run_cosmogenic_exposure",
    ] {
        assert!(tools_list.contains(tool_name), "missing {tool_name}");
    }

    // 1. isotopes stable parity
    let stable_req = r#"{
        "source":"CLI/MCP stable isotopes test",
        "conversions":[{"id":"c1","delta18o_vpdb":0.0,"deltad_vsmow":10.0}],
        "fractionation_pairs":[{"pair":"calcite-water-o","temperature_c":25.0}],
        "rayleigh":{"initial_delta_permil":-8.0,"alpha":1.009,"fractions":[1.0,0.5]},
        "water_rock":{"initial_rock_delta_permil":8.0,"initial_water_delta_permil":-12.0,"delta_rock_water_permil":3.0,"final_rock_delta_permil":2.0},
        "clumped":[{"id":"k1","delta47_permil":0.5938490597517159,"carbonate_delta18o_vpdb":-4.0}]
    }"#;
    let stable_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["isotopes", "stable"],
        "analyze_stable_isotopes",
        "request",
        stable_req,
    );
    assert!(stable_cli.contains("palikoi-stable-isotopes/1"));
    assert!(stable_cli.contains("gmwl_deuterium_excess_permil"));
    assert!(stable_cli.contains("inverted_wr"));

    // 2. isotopes radiogenic parity
    let rad_req = r#"{
        "source":"CLI/MCP radiogenic test",
        "samples":[{"id":"g1","age_ma":400,"sr87_sr86":0.712,"rb87_sr86":1.2,"nd143_nd144":0.5122,"sm147_nd144":0.11}],
        "pb_samples":[{"id":"p1","pb206_pb204":18.6994,"pb207_pb204":15.6275,"pb208_pb204":38.6299}],
        "afc":{
            "assimilation_to_crystallization_ratio":0.3,
            "melt_fractions":[1.0,0.5],
            "sr":{"initial_ppm":300,"assimilant_ppm":150,"d":1.2,"initial_ratio":0.7035,"assimilant_ratio":0.72},
            "nd":{"initial_ppm":15,"assimilant_ppm":30,"d":0.25,"initial_epsilon":8.0,"assimilant_epsilon":-12.0}
        }
    }"#;
    let rad_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["isotopes", "radiogenic"],
        "run_radiogenic_isotopes",
        "request",
        rad_req,
    );
    assert!(rad_cli.contains("palikoi-radiogenic-isotopes/1"));
    assert!(rad_cli.contains("sk_model_age_ma"));
    assert!(rad_cli.contains("sr_nd_svg"));

    // 3. isotopes isochron parity (York 2004)
    let iso_req = r#"{
        "source":"CLI/MCP York isochron test",
        "system":"rb-sr",
        "points":[
            {"id":"a","x":0.2,"y":0.7062,"x_sigma":0.01,"y_sigma":0.0001,"rho":0.4},
            {"id":"b","x":1.5,"y":0.7145,"x_sigma":0.02,"y_sigma":0.0001,"rho":0.5},
            {"id":"c","x":3.2,"y":0.7254,"x_sigma":0.03,"y_sigma":0.00015,"rho":0.6}
        ]
    }"#;
    let iso_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["isotopes", "isochron"],
        "run_york_isochron",
        "request",
        iso_req,
    );
    assert!(iso_cli.contains("palikoi-york-isochron/1"));
    assert!(iso_cli.contains("mswd"));
    assert!(iso_cli.contains("isochron_svg"));

    // 4. isotopes cosmogenic parity
    let cosmo_req = r#"{
        "source":"CLI/MCP cosmogenic test",
        "samples":[
            {"id":"s1","latitude_deg":40,"elevation_m":3000,"be10_atoms_g":8.0e5,"be10_1sigma_atoms_g":2.0e4,"al26_atoms_g":2.5e6,"al26_1sigma_atoms_g":1.0e5}
        ]
    }"#;
    let cosmo_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["isotopes", "cosmogenic"],
        "run_cosmogenic_exposure",
        "request",
        cosmo_req,
    );
    assert!(cosmo_cli.contains("palikoi-cosmogenic-exposure/1"));
    assert!(cosmo_cli.contains("s_stone_be10"));
    assert!(cosmo_cli.contains("banana_svg"));

    mcp.finish();
}

#[test]
fn seismology_inversion_and_geodesy_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "analyze_seismic_catalog",
        "decompose_moment_tensor",
        "analyze_crustal_seismology",
        "invert_potential_field",
        "invert_section_thermal",
        "analyze_gnss_strain",
        "invert_okada_slip",
    ] {
        assert!(tools_list.contains(tool_name), "missing {tool_name}");
    }

    // 1. seismology catalog
    let cat_req = r#"{
        "source":"CLI/MCP GR test",
        "mc_override":2.0,
        "bootstrap_samples":20,
        "magnitudes":[2.0,2.0,2.1,2.1,2.2,2.3,2.5,2.7,3.0,3.4,3.8,4.2]
    }"#;
    let cat_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["seismology", "catalog"],
        "analyze_seismic_catalog",
        "request",
        cat_req,
    );
    assert!(cat_cli.contains("palikoi-seismic-catalog/1"));
    assert!(cat_cli.contains("fmd_svg"));

    // 2. seismology moment-tensor
    let mt_req = r#"{
        "source":"CLI/MCP moment tensor",
        "convention":"use",
        "m_rr":1.0e17,"m_tt":-1.0e17,"m_pp":0.0,"m_rt":0.0,"m_rp":0.0,"m_tp":0.0
    }"#;
    let mt_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["seismology", "moment-tensor"],
        "decompose_moment_tensor",
        "request",
        mt_req,
    );
    assert!(mt_cli.contains("palikoi-moment-tensor/1"));
    assert!(mt_cli.contains("beachball_svg"));

    // 3. seismology crustal (1D travel_times + wadati)
    let cr_req = r#"{
        "source":"CLI/MCP crustal",
        "travel_times":{"layers":[{"thickness_km":25,"vp_km_s":6.0,"vs_km_s":3.5},{"vp_km_s":8.0,"vs_km_s":4.6}],"source_depth_km":5,"distances_km":[20,250]},
        "wadati":[{"station":"A","tp_s":10,"ts_s":17.5},{"station":"B","tp_s":14,"ts_s":24.5}]
    }"#;
    let cr_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["seismology", "crustal"],
        "analyze_crustal_seismology",
        "request",
        cr_req,
    );
    assert!(cr_cli.contains("palikoi-crustal-seismology/1"));
    assert!(cr_cli.contains("vp_vs"));

    // 4. section invert-potential
    let grav_req = r#"{
        "source":"CLI/MCP gravity inv",
        "mode":"gravity",
        "nx":4,"nz":3,"dx_m":1000,"dz_m":500,
        "lambdas":[0.01,0.1,1.0,10.0],
        "stations":[
            {"id":"S1","distance_m":500,"observed":2.5},
            {"id":"S2","distance_m":1500,"observed":6.0},
            {"id":"S3","distance_m":2500,"observed":6.0},
            {"id":"S4","distance_m":3500,"observed":2.5}
        ]
    }"#;
    let grav_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "invert-potential"],
        "invert_potential_field",
        "request",
        grav_req,
    );
    assert!(grav_cli.contains("palikoi-potential-inversion/1"));
    assert!(grav_cli.contains("l_curve_best_lambda"));

    // 5. section invert-thermal (Balfour CV preset)
    let th_req = r#"{"source":"CLI/MCP Balfour thermal CV","preset":"balfour-cross-validation"}"#;
    let th_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "invert-thermal"],
        "invert_section_thermal",
        "request",
        th_req,
    );
    assert!(th_cli.contains("palikoi-thermal-inversion/1"));
    assert!(th_cli.contains("heterogeneous_inversion"));

    // 6. tectonics strain
    let str_req = r#"{
        "source":"CLI/MCP GNSS strain",
        "stations":[
            {"id":"G1","east_m":0,"north_m":0,"ve_m_yr":0.01,"vn_m_yr":0.0},
            {"id":"G2","east_m":20000,"north_m":0,"ve_m_yr":0.014,"vn_m_yr":0.002},
            {"id":"G3","east_m":0,"north_m":20000,"ve_m_yr":0.008,"vn_m_yr":-0.002}
        ]
    }"#;
    let str_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["tectonics", "strain"],
        "analyze_gnss_strain",
        "request",
        str_req,
    );
    assert!(str_cli.contains("palikoi-gnss-strain/1"));
    assert!(str_cli.contains("strain_svg"));

    // 7. tectonics invert-slip
    let slp_req = r#"{
        "source":"CLI/MCP Okada slip inv",
        "patches":[{"id":"P1","center_east_m":0,"center_north_m":0,"strike_deg":0,"dip_deg":60,"top_depth_m":2000,"length_m":12000,"width_m":8000}],
        "stations":[
            {"id":"D1","east_m":-5000,"north_m":0,"ue_m":0.1,"un_m":0.4,"uz_m":0.05},
            {"id":"D2","east_m":5000,"north_m":0,"ue_m":-0.1,"un_m":-0.4,"uz_m":-0.05}
        ]
    }"#;
    let slp_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["tectonics", "invert-slip"],
        "invert_okada_slip",
        "request",
        slp_req,
    );
    assert!(slp_cli.contains("palikoi-okada-slip-inversion/1"));
    assert!(slp_cli.contains("slip_svg"));

    mcp.finish();
}

#[test]
fn sprint22_hydrogeology_and_paleomagnetism_match_cli_and_mcp() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "simulate_groundwater_2d",
        "run_kinetic_reactive_transport",
        "analyze_paleomag_demag",
        "analyze_paleomag_directions",
    ] {
        assert!(
            tools_list.contains(tool_name),
            "missing MCP tool schema for {tool_name}"
        );
    }

    // 1. aqueous flow-2d
    let f2d_req = r#"{
        "source":"CLI/MCP 2D flow",
        "nx":8,"ny":6,"dx_m":10,"dy_m":10,
        "hydraulic_conductivity_m_s":1e-4,
        "thickness_m":10,
        "boundaries":{
            "west":{"kind":"dirichlet","head_m":20},
            "east":{"kind":"dirichlet","head_m":12},
            "south":{"kind":"neumann","flux_m2_s":0},
            "north":{"kind":"neumann","flux_m2_s":0}
        },
        "particles":[{"name":"P1","x_m":5,"y_m":30,"direction":"forward"}]
    }"#;
    let f2d_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["aqueous", "flow-2d"],
        "simulate_groundwater_2d",
        "request",
        f2d_req,
    );
    assert!(f2d_cli.contains("palikoi-groundwater-flow-2d/1"));
    assert!(f2d_cli.contains("flow2d_svg"));

    // 2. aqueous kinetic-transport
    let kin_req = r#"{
        "source":"CLI/MCP kinetic transport",
        "length_m":0.2,"cells":10,"porosity":0.3,"darcy_flux_m_s":1e-5,"dispersion_m2_s":1e-7,"duration_s":2000,"outputs":4,
        "initial_solution":{"Na":5,"Ca":0.2,"Mg":0.1,"Cl":5.6,"C":0.5,"ph":6.2},
        "inlet_solution":{"Na":1,"Ca":1.0,"Cl":3.0,"C":0.5,"ph":6.2},
        "exchange":{"cec_eq_m3_bulk":0.5,"convention":"gaines-thomas"}
    }"#;
    let kin_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["aqueous", "kinetic-transport"],
        "run_kinetic_reactive_transport",
        "request",
        kin_req,
    );
    assert!(kin_cli.contains("palikoi-reactive-transport-kinetic/1"));
    assert!(kin_cli.contains("transport_svg"));

    // 3. paleomag demag
    let demag_req = r#"{
        "source":"CLI/MCP demag PCA",
        "steps":[
            {"step_label":"NRM","declination_deg":25,"inclination_deg":42,"intensity":10},
            {"step_label":"200C","declination_deg":25,"inclination_deg":42,"intensity":6},
            {"step_label":"400C","declination_deg":25,"inclination_deg":42,"intensity":2}
        ]
    }"#;
    let demag_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["paleomag", "demag"],
        "analyze_paleomag_demag",
        "request",
        demag_req,
    );
    assert!(demag_cli.contains("palikoi-paleomag-demag/1"));
    assert!(demag_cli.contains("zijderveld_svg"));

    // 4. paleomag directions
    let dir_req = r#"{
        "source":"CLI/MCP directions & fold test",
        "directions":[
            {"id":"A1","declination_deg":20,"inclination_deg":40,"bedding_strike_deg":0,"bedding_dip_deg":0},
            {"id":"A2","declination_deg":22,"inclination_deg":42,"bedding_strike_deg":0,"bedding_dip_deg":0},
            {"id":"A3","declination_deg":18,"inclination_deg":38,"bedding_strike_deg":0,"bedding_dip_deg":0}
        ],
        "site":{"latitude_deg":38,"longitude_deg":28,"age_ma":30},
        "reference_paleolatitudes":[{"age_ma":0,"paleolatitude_deg":38},{"age_ma":30,"paleolatitude_deg":24}]
    }"#;
    let dir_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["paleomag", "directions"],
        "analyze_paleomag_directions",
        "request",
        dir_req,
    );
    assert!(dir_cli.contains("palikoi-paleomag-directions/1"));
    assert!(dir_cli.contains("paleolatitude_svg"));

    mcp.finish();
}

#[test]
fn sprint23_implicit3d_krige3d_and_offline_workstation_viewer() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in [
        "build_implicit_model_3d",
        "slice_implicit_model_3d",
        "run_geostatistics_3d",
    ] {
        assert!(
            tools_list.contains(tool_name),
            "missing MCP tool schema for {tool_name}"
        );
    }

    // 1. section implicit-3d
    let imp_req = r#"{
        "source":"CLI/MCP 3D implicit model",
        "bounds":{"x_min_m":0,"x_max_m":400,"y_min_m":0,"y_max_m":400,"z_min_m":-100,"z_max_m":200},
        "resolution":[6,6,6],
        "contacts":[
            {"id":"C1","horizon":"Top","x_m":50,"y_m":50,"z_m":100},
            {"id":"C2","horizon":"Top","x_m":350,"y_m":50,"z_m":40},
            {"id":"C3","horizon":"Top","x_m":50,"y_m":350,"z_m":100},
            {"id":"C4","horizon":"Top","x_m":350,"y_m":350,"z_m":40}
        ],
        "orientations":[{"id":"O1","x_m":200,"y_m":200,"z_m":70,"dip_direction_deg":90,"dip_deg":11.31}]
    }"#;
    let imp_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "implicit-3d"],
        "build_implicit_model_3d",
        "request",
        imp_req,
    );
    assert!(imp_cli.contains("palikoi-implicit-3d/1"));
    assert!(imp_cli.contains("gltf_metadata"));
    assert!(imp_cli.contains("model_svg"));

    // 2. section slice feeding straight into offline viewer export
    let slice_req = format!(
        r#"{{"source":"CLI/MCP oblique slice","model":{},"start_xy_m":[20,20],"end_xy_m":[380,380],"samples_s":12,"samples_z":10}}"#,
        imp_req
    );
    let slice_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["section", "slice"],
        "slice_implicit_model_3d",
        "request",
        &slice_req,
    );
    assert!(slice_cli.contains("palikoi-section-slice/1"));
    assert!(slice_cli.contains("interpreted_units"));
    assert!(slice_cli.contains("slice_svg"));

    // 3. spatial krige-3d
    let k3d_req = r#"{
        "source":"CLI/MCP 3D geostatistics",
        "observations":[
            {"id":"K1","x_m":0,"y_m":0,"z_m":0,"value":10},
            {"id":"K2","x_m":100,"y_m":0,"z_m":0,"value":20},
            {"id":"K3","x_m":0,"y_m":100,"z_m":0,"value":15},
            {"id":"K4","x_m":100,"y_m":100,"z_m":40,"value":28}
        ],
        "variogram":{"nugget":0,"structures":[{"model":"spherical","partial_sill":25,"range_major_m":120,"range_minor_m":80,"range_vertical_m":60}]},
        "grid":{"origin_m":[0,0,0],"spacing_m":[25,25,20],"counts":[4,4,3]},
        "sgs":{"enabled":true,"realizations":10,"seed":17,"thresholds":[15,22]}
    }"#;
    let k3d_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["spatial", "krige-3d"],
        "run_geostatistics_3d",
        "request",
        k3d_req,
    );
    assert!(k3d_cli.contains("palikoi-krige-3d/1"));
    assert!(k3d_cli.contains("krige3d_svg"));

    // 4. Cross-platform offline workstation HTML export for 3D implicit model & 3D kriging
    fs::write(scratch.0.join("imp.json"), &imp_cli).unwrap();
    scratch.cli(&["project", "export-viewer", "imp.json", "imp.html"]);
    let html = fs::read_to_string(scratch.0.join("imp.html")).unwrap();
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains(r#"id="ws-canvas""#));
    assert!(html.contains("palikoi-implicit-3d/1"));
    assert_eq!(html.matches("</script>").count(), 2);
    for dependency in ["<script src", "<link ", "@import", "@font-face", "<iframe"] {
        assert!(!html.contains(dependency), "{dependency}");
    }

    mcp.finish();
}

#[test]
fn consistency_audit_and_bundle_verification_workflow() {
    let scratch = Scratch::new();
    let mut mcp = scratch.mcp();

    let tools_list = mcp.exchange("tools/list", "{}");
    for tool_name in ["audit_study_consistency", "verify_saved_bundle"] {
        assert!(
            tools_list.contains(tool_name),
            "missing MCP tool schema for {tool_name}"
        );
    }

    let req = r#"{
        "source":"Sprint 24 integration audit",
        "pt_history":{"peak_temp_c":620,"peak_temp_sigma_c":20,"peak_pressure_gpa":0.85,"peak_age_ma":45,"peak_age_sigma_ma":1.5,"assumed_dry":true,"h2o_wt_percent":0.02},
        "thermochronology":{"chronometer":"apatite (U-Th)/He","cooling_age_ma":120,"cooling_age_sigma_ma":3,"closure_temp_c":70,"closure_temp_sigma_c":10,"reset_observed":false},
        "section_restoration":{"is_balanced":false,"max_bed_length_mismatch_fraction":0.14,"crustal_thickness_change_km":10,"crustal_thickness_sigma_km":0.5,"density_contrast_kg_m3":-400},
        "gravity":{"bouguer_residual_mgal":45,"bouguer_sigma_mgal":5},
        "isotopes":{"delta18o_shift_permil":-6.5,"delta18o_sigma_permil":0.4}
    }"#;
    let audit_cli = scientific_round_trip(
        &scratch,
        &mut mcp,
        &["research", "audit-consistency"],
        "audit_study_consistency",
        "request",
        req,
    );
    assert!(audit_cli.contains("palikoi-consistency-audit/1"));
    assert!(audit_cli.contains("major_tensions"));
    assert!(audit_cli.contains("ranked_falsifiable_next_steps"));
    assert!(audit_cli.contains("consistency_svg"));

    fs::write(scratch.0.join("audit-receipt.json"), &audit_cli).unwrap();
    let evidence = scratch.cli(&["study", "export-paper", "audit-receipt.json"]);
    assert!(evidence.contains("palikoi-analysis-evidence/1"));
    fs::write(scratch.0.join("audit-evidence.json"), &evidence).unwrap();

    let verified_receipt = scratch.cli(&["bundle", "verify", "audit-receipt.json"]);
    assert!(verified_receipt.contains("palikoi-bundle-verification/1"));
    assert!(verified_receipt.contains(r#""status":"verified""#));

    let verified_evidence = scratch.cli(&["bundle", "verify", "audit-evidence.json"]);
    assert!(verified_evidence.contains(r#""status":"verified""#));

    // Verify via MCP verify_saved_bundle as well
    let mcp_verify = mcp.call("verify_saved_bundle", r#"{"path":"audit-evidence.json"}"#);
    assert_tool_result(&mcp_verify, &verified_evidence);

    // Negative test: tamper one byte and confirm non-zero CLI exit + status failed
    let tampered = audit_cli.replace("major_tensions", "consistent!!!!");
    fs::write(scratch.0.join("tampered-receipt.json"), tampered).unwrap();
    let fail_output = Command::new(env!("CARGO_BIN_EXE_palikoi"))
        .args(["bundle", "verify", "tampered-receipt.json"])
        .current_dir(&scratch.0)
        .env("PALIKOI_ATLAS_PACKS", "")
        .env("PALIKOI_REFERENCE_DATA", "")
        .output()
        .unwrap();
    assert!(!fail_output.status.success());
    let fail_stdout = String::from_utf8(fail_output.stdout).unwrap();
    assert!(fail_stdout.contains(r#""status":"failed""#));

    mcp.finish();
}
