#!/usr/bin/env python3
"""Verify a candidate executable with the staged offline research controls."""

import argparse
import csv
from decimal import Decimal
import json
import math
import os
from pathlib import Path
import platform
import subprocess
from statistics import mean

from local_reference import reference_directory, required_reference
from validate_16lzwx2 import capsule_report
from validate_buchan_transect import validate as validate_buchan
from validate_project_replay import read_json, sha256, validate as validate_projects
from validate_portable_model import verify as verify_portable_model
from validate_subsurface_sections import ARGUMENTS as SECTION_ARGUMENTS, verify as verify_subsurface
from validate_terrain_sections import profile_cases, validate as validate_profile


ROOT = Path(__file__).resolve().parents[1]
PROTOCOLS = ("2025-03-26", "2025-06-18", "2025-11-25")
NATIVE_ONLY = {"assets/plate-boundaries.txt", "assets/plate-history.csv",
               "assets/moon-structures.txt"}


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def cli(binary, *args):
    return json.loads(subprocess.check_output([binary, *args], text=True))


def verify_data_manifest(binary):
    manifest = ROOT / "docs/release-data-sources.json"
    data = read_json(manifest)
    require(data["format"] == "mantlume-release-data-sources/1", "Unknown release data manifest format.")
    contents = binary.parent.parent
    bundled = contents / "Resources/ReleaseData.json"
    packaged = contents.name == "Contents" and contents.parent.suffix == ".app"
    if packaged:
        require(bundled.is_file() and bundled.read_bytes() == manifest.read_bytes(),
                "The signed app's data inventory differs from the source inventory.")
        for notice in ("LICENSE", "NOTICE"):
            bundled_notice = bundled.with_name(notice)
            require(bundled_notice.is_file() and bundled_notice.read_bytes() == (ROOT / notice).read_bytes(),
                    f"The signed app's {notice} differs from the source file.")
        if binary.with_name("palikoi-paper").is_file():
            for notice in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md"):
                require((bundled.parent / "CraftLibs" / notice).is_file(),
                        f"The signed app is missing the CraftLibs {notice}.")
    executable = binary.read_bytes()
    names = set()
    embedded = 0
    external = set()
    reference = reference_directory()
    for source in data["sources"]:
        for path, digest in source["files_sha256"].items():
            require(path not in names, f"Repeated provenance for {path}.")
            if source["status"] == "review" and source.get("release_preview"):
                external.add(path)
                edition = reference / Path(path).name if reference else None
                if edition and edition.is_file():
                    require(sha256(edition) == digest, f"{edition} differs from the release data manifest.")
                    require(edition.read_bytes() not in executable, f"{path} was embedded in the preview.")
                names.add(path)
                continue
            require(sha256(ROOT / path) == digest, f"{path} differs from the release data manifest.")
            native_only = path in NATIVE_ONLY or path.endswith(".jpg")
            if path != "assets/palikoi-icon.png" and (not native_only or platform.system() == "Darwin"):
                # Check the full file rather than reporting a compiled-in copy of the expected digest.
                # The source PNG is converted into a separate bundle resource at packaging time.
                require((ROOT / path).read_bytes() in executable, f"{path} is missing from the candidate binary.")
                embedded += 1
            names.add(path)
    assets = {file.relative_to(ROOT).as_posix() for file in (ROOT / "assets").rglob("*") if file.is_file()}
    bundled_assets = {path for path in names - external if path.startswith("assets/")}
    require(assets - external == bundled_assets,
            "The release data manifest must account for each bundled asset.")
    return {"manifest_sha256": sha256(manifest), "pinned_files": len(names),
            "embedded_files_verified": embedded, "matching_bundle_resource": packaged,
            "external_source_files": len(external), "source_groups": len(data["sources"])}


def verify_age_import(binary, output):
    source = output / "locale-fixture.csv"
    source.write_text(
        "sample_id;latitude;longitude;age;age_unit;method;material;citation;citation_url;"
        "uncertainty;uncertainty_basis;elevation;elevation_unit;vertical_datum\n"
        "locale-fixture;37,75;15,20;1.234,5;ka;synthetic;fixture;Synthetic parser control;"
        "https://example.org/parser-test;20,1;1sigma;100;ft;test datum\n"
        "unicode-fixture;٣٧٫٧٥;१५٫२०;١٬٢٣٤٫٥;ka;synthetic;fixture;Other parser control;"
        "https://example.org/parser-test;۲۰٫۱;1sigma;１００;us-ft;test datum\n",
        encoding="utf-8",
    )
    pack = output / "date-import"
    imported = cli(binary, "atlas", "import-ages", source, pack, "locale-fixture", "semicolon-comma")
    verified = cli(binary, "atlas", "verify", pack)
    record = cli(binary, "atlas", "feature", pack, "dated-specimens", "1")
    original = record["attributes"]["original"]
    require(imported == verified and original["sample_id"] == "locale-fixture"
            and original["citation_url"] == "https://example.org/parser-test",
            "The imported pack or its source attributes changed on reopen.")
    source_fields = original["source_fields"]
    require(source_fields["age"] == "1.234,5" and source_fields["elevation_unit"] == "ft"
            and source_fields["vertical_datum"] == "test datum",
            "The importer lost the original numeric notation, elevation unit or datum.")
    expected = {"age_ma": 1.2345, "uncertainty_2sigma_ma": 0.0402, "elevation_m": 30.48}
    for field, value in expected.items():
        require(math.isclose(original[field], value, rel_tol=0, abs_tol=1e-12),
                f"The importer converted {field} incorrectly.")
    unicode_row = cli(binary, "atlas", "feature", pack, "dated-specimens", "2")["attributes"]["original"]
    require(unicode_row["source_fields"]["age"] == "١٬٢٣٤٫٥"
            and unicode_row["age_ma"] == original["age_ma"]
            and math.isclose(unicode_row["elevation_m"], 120000 / 3937, rel_tol=0, abs_tol=1e-12),
            "The importer changed localized source text, a Unicode age, or a U.S. survey foot.")
    return {"source_notation": "semicolon-comma and Unicode controls", "fixture_records": 2,
            **{field: original[field] for field in expected}}


def verify_literature(binary):
    catalog = cli(binary, "atlas", "sources")
    products = {product["id"] for source in catalog for product in source["direct_products"]}
    required_products = {
        "au-interpreted-ages", "au-luhf-summary", "au-luhf-spot",
        "pds-supercam-collections", "pds-supercam-spectra", "pds-diviner-collections",
        "macrostrat-map", "macrostrat-columns", "macrostrat-map-sources", "pbdb-fossil-collections",
        "bgs-boreholes", "bgs-engineering-bedrock", "bgs-rock-specimens", "usgs-quaternary-faults",
    }
    require(required_products <= products, "The public database catalog lost a verified product.")
    screen = cli(binary, "atlas", "literature")
    dois = {paper["doi"] for author in screen["authors"] for paper in author["papers"]}
    data = [row for row in screen["data_verification"]["matches"] if row.get("date_records")]
    count = sum(row["date_records"] for row in data)
    datasets = screen["dataset_inventory"]["datasets"]
    require(len(screen["authors"]) == 500 and len(dois) == 1087 and len(data) == 16
            and count == 21789 and len(datasets) == 155, "The literature controls differ from the pinned screen.")
    require(all(link["paper_doi"] in dois for dataset in datasets for link in dataset["paper_links"]),
            "A dataset link does not have an exact screened paper.")
    require(cli(binary, "atlas", "literature-datasets") == datasets,
            "The dataset picker inventory differs from the published screen.")
    profile = cli(binary, "atlas", "researchers", "rank:215")
    require(len(profile) == 1 and profile[0]["name"] == "Charles H. Langmuir"
            and profile[0]["verified_datasets"][0]["doi"].endswith(".857521"),
            "The verified Toluca dataset is not linked to its ranked contributor.")
    ages = cli(binary, "atlas", "keskin")
    example = cli(binary, "atlas", "keskin", "MK259")
    require(len(ages["records"]) == 18 and example["record"]["age_ma"] == 6.54
            and example["record"]["uncertainty_1sigma_ma"] == 0.14
            and example["timescale"]["context"][-1]["name"] == "Messinian",
            "Keskin observation or ICS context changed.")
    return {"public_catalogs": len(catalog), "direct_product_levels": len(products),
            "indexed_scholars": len(screen["authors"]), "screened_dois": len(dois),
            "dataset_doi_links": len(datasets),
            "mapped_date_records": count, "keskin_erzurum_kars_records": len(ages["records"])}


def verify_toluca(binary):
    fixture = ROOT / "examples/toluca-assay-mixing.json"
    request = read_json(fixture)
    report = cli(binary, "atlas", "toluca")
    result = cli(binary, "experiment", fixture)
    raw_path = ROOT / "assets/pangaea/857521.tab"
    raw = raw_path.read_text().split("*/", 1)[1].lstrip("\r\n")
    table = list(csv.reader(raw.splitlines(), delimiter="\t"))
    publisher = {line[0].rsplit("_", 1)[1]: line for line in table[1:]}
    require(len(report["records"]) == len(publisher) == 13
            and report["source"]["license"] == "CC BY 3.0"
            and report["source"]["raw_tsv_sha256"] == sha256(raw_path),
            "The Toluca source identity, terms or specimen count changed.")
    for row in report["records"]:
        require(row["original_fields"] == dict(zip(table[0], publisher[row["sample_id"]], strict=True)),
                f"The original Toluca row {row['sample_id']} changed.")
    first, second = (publisher[request[name]] for name in ("first_sample", "second_sample"))
    columns = [(i, table[0][i].split(" ", 1)[0]) for i in range(6, 39) if first[i] and second[i]]
    checked = 0
    for fraction, frame in zip(request["mass_fractions_of_second"], result["frames"], strict=True):
        require(fraction == frame["mass_fraction_of_second"] and len(frame["components"]) == len(columns),
                "The Toluca fractions or analyte set changed.")
        for (column, name), value in zip(columns, frame["components"], strict=True):
            amount = Decimal(str(fraction))
            expected = (1 - amount) * Decimal(first[column]) + amount * Decimal(second[column])
            require(value["component"] == name and value["unit"] == ("wt_percent" if column < 16 else "mg_per_kg")
                    and math.isclose(value["mixture"], float(expected), abs_tol=1e-12, rel_tol=0),
                    f"The Toluca mass balance changed for {name} at fraction {fraction}.")
            checked += 1
    return {"publisher_sha256": sha256(raw_path), "specimens": len(publisher),
            "components_per_fraction": len(columns), "verified_values": checked}, request, result


def verify_plate(binary, pack):
    fixture = read_json(ROOT / "tests/fixtures/earthbyte-3.0-replay.json")
    request = ROOT / fixture["request"]
    topology = fixture["topology"]
    require(sha256(pack / "manifest.json") == fixture["pack_manifest_sha256"],
            "The plate manifest differs from the PyGPlates-verified input.")
    verified = cli(binary, "atlas", "verify", pack, "--preset", fixture["pack_id"])
    model = verified["plate_model"]
    require(verified["version"] == fixture["pack_version"]
            and model["snapshots"] == fixture["frame_count"]
            and model["source_archive_sha256"] == fixture["model_archive_sha256"],
            "The plate model version, frame count or publisher archive digest changed.")
    point_result = cli(binary, "atlas", "reconstruct", pack, request)
    expected = fixture["expected_positions_deg"]
    require(len(point_result["points"]) == len(expected), "The point response lost fixture rows.")
    for point, observed in zip(read_json(request)["points"], point_result["points"], strict=True):
        label = point["label"]
        target = expected[label]
        require(observed["input"] == point, f"{label} lost an input field.")
        value = observed["reconstructed"]
        if target is None:
            require(value is None and observed["status"] == "no_rotation_path", f"{label} should be unresolved.")
            continue
        require(observed["status"] == "reconstructed" and value is not None
                and all(math.isclose(value[key], number, abs_tol=1e-8, rel_tol=0)
                        for key, number in zip(("latitude", "longitude"), target, strict=True)),
                f"{label} differs from the verified reference coordinate.")
        require(observed["plate_chain"][-1]["fixed_plate_id"] == model["anchor_plate_id"],
                f"{label} does not resolve to the pinned anchor.")
    frame_result = cli(binary, "atlas", "plate-topology", pack, str(topology["age_ma"]))
    require(frame_result["snapshot_sha256"] == topology["sha256"]
            and all(frame_result["statistics"][key] == value for key, value in topology.items() if key != "sha256"),
            "The resolved 120 Ma geometry differs from the plate benchmark.")
    return fixture, point_result, frame_result


def verify_mcp(binary, pack, fixture, points, frame, capsule, request, subsurface_pack, section, toluca_request, toluca_result):
    version = subprocess.check_output([binary, "--version"], text=True).strip().split(maxsplit=1)[1]
    identity = {"pack_id": fixture["pack_id"], "version": fixture["pack_version"]}
    environment = {**os.environ, "PALIKOI_ATLAS_PACKS": os.pathsep.join(map(str, (pack, subsurface_pack)))}
    commands = [
        ("researcher_inventory", {"query": "rank:215"}, {"researchers": cli(binary, "atlas", "researchers", "rank:215")}),
        ("literature_dataset_inventory", {"query": "PANGAEA.857521"},
         {"datasets": cli(binary, "atlas", "literature-datasets", "PANGAEA.857521")}),
        ("read_toluca_assays", {"sample_id": "AN160"}, cli(binary, "atlas", "toluca", "AN160")),
        ("run_toluca_assay_mixing", {"experiment": toluca_request}, toluca_result),
        ("reconstruct_plate_points", {**identity, "points": [entry["input"] for entry in points["points"]]}, points),
        ("read_plate_topology", {**identity, "age_ma": frame["statistics"]["age_ma"]}, frame),
        ("run_metabasite_path", {"experiment": request}, capsule),
        ("list_geology_sources", {}, {"sources": cli(binary, "atlas", "sources")}),
        ("earth_timescale", {"age_ma": 1061}, cli(binary, "timescale", "1061")),
        ("read_subsurface_section", {"pack_id": section["source"]["pack_id"],
                                    "version": section["source"]["pack_version"],
                                    "layer": section["source"]["layer"]["id"], **SECTION_ARGUMENTS}, section),
    ]
    tool_schemas = None
    for protocol in PROTOCOLS:
        requests = [
            {"method": "initialize", "id": 1, "params": {"protocolVersion": protocol}},
            {"method": "notifications/initialized"},
            {"method": "tools/list", "id": 2},
        ]
        for index, (name, arguments, _) in enumerate(commands, 3):
            requests.append({"method": "tools/call", "id": index, "params": {"name": name, "arguments": arguments}})
        invalid = {"name": "read_plate_topology", "arguments": {**identity, "age_ma": 120.5}}
        requests.append({"method": "tools/call", "id": len(commands) + 3, "params": invalid})
        stream = "\n".join(json.dumps({"jsonrpc": "2.0", **message}) for message in requests) + "\n"
        replies = subprocess.run([binary, "mcp"], input=stream, env=environment, text=True,
                                 capture_output=True, check=True)
        responses = [json.loads(line) for line in replies.stdout.splitlines()]
        require([line.get("id") for line in responses] == list(range(1, len(commands) + 4)),
                f"MCP {protocol} produced incorrect response IDs or replied to a notification.")
        initialized = responses[0]["result"]
        require(initialized["protocolVersion"] == protocol and initialized["serverInfo"]["version"] == version,
                f"MCP {protocol} returned a different protocol or binary version.")
        tools = {tool["name"]: tool["inputSchema"] for tool in responses[1]["result"]["tools"]}
        selected = {name: tools[name] for name, _, _ in commands}
        require(tool_schemas is None or tool_schemas == selected, f"MCP {protocol} changed the tool schema.")
        tool_schemas = selected
        for response, (name, _, expected) in zip(responses[2:-1], commands, strict=True):
            require(response["result"].get("structuredContent") == expected,
                    f"MCP {protocol} {name} differs from the CLI.")
            require(json.loads(response["result"]["content"][0]["text"]) == expected,
                    f"Text result for MCP {protocol} {name} differs from the CLI.")
        require(responses[-1]["result"].get("isError") is True,
                f"MCP {protocol} accepted a fractional topology snapshot age.")
    return {"protocol_versions": list(PROTOCOLS), "matched_cli_tools": [name for name, _, _ in commands]}


def verify_replays(binary, legacy, output, planetary_only=False):
    replay = output / "projects"
    replay.mkdir()
    validate_projects(binary, legacy, replay, planetary_only=planetary_only)
    return read_json(replay / "project-replay-verification.json")


def verify_capsules(binary):
    experiment = ROOT / "examples/16lzwx2-metabasite-path.json"
    capsule = cli(binary, "experiment", experiment)
    comparisons = capsule_report(capsule, read_json(required_reference("16lzwx2-wang.json")))
    errors = [row["difference_mode_wt_percentage_points"]["liq"] for row in comparisons if row["held_out"]]
    require(len(errors) == 3 and all(value < 0 for value in errors),
            "The held-out metabasite melt comparisons changed.")
    summary = {"held_out_runs": len(errors), "signed_melt_error_wt_percentage_points": errors,
               "mean_absolute_melt_error_wt_percentage_points": mean(map(abs, errors))}
    return summary, capsule, read_json(experiment)


def verify_study(binary, study, output):
    buchan = output / "buchan"
    buchan.mkdir()
    validate_buchan(binary, study / "earth-uk-buchan-observations", study / "earth-uk-bgs-625k", buchan)
    return read_json(buchan / "buchan-kinnairdy-verification.json")


def verify(binary, stage, output, portable=None):
    output.mkdir(parents=True, exist_ok=False)
    candidate = subprocess.check_output([binary, "--version"], text=True).strip()
    checks, failures = {}, {}

    def check(name, run):
        try:
            return run()
        except Exception as error:
            failures[name] = str(error) or repr(error)
            return None

    legacy = stage / "controls"
    profiles = profile_cases(stage / "terrain/earth-relief-etopo2", legacy / "v0.2.1/moon-apollo15-hadley",
                             legacy / "v0.2.1/mars-gale-bradbury")
    checks["data_manifest"] = check("data_manifest", lambda: verify_data_manifest(binary))
    checks["projects"] = check("projects", lambda: verify_replays(binary, legacy, output, planetary_only=portable is not None))
    if portable is not None:
        checks["portable_projects"] = check("portable_projects", lambda: verify_portable_model(
            binary, stage, portable, output / "portable-projects", False
        ))
    checks["terrain_sections"] = check("terrain_sections", lambda: {
        name: validate_profile(binary, output / f"{name}.csv", *case) for name, case in profiles.items()
    })
    subsurface = check("subsurface_sections", lambda: verify_subsurface(binary, output))
    if subsurface:
        checks["subsurface_sections"] = subsurface[2]
    checks["dated_sample_import"] = check("dated_sample_import", lambda: verify_age_import(binary, output))
    checks["literature"] = check("literature", lambda: verify_literature(binary))
    toluca = check("toluca_assay_mixing", lambda: verify_toluca(binary))
    if toluca:
        checks["toluca_assay_mixing"] = toluca[0]
    model = stage / "earth-zahirovic-2022"
    plates = check("plate_reconstruction", lambda: verify_plate(binary, model))
    capsules = check("metabasite", lambda: verify_capsules(binary))
    if plates:
        fixture, points, frame = plates
        checks["plate_reconstruction"] = {"verified_frames": fixture["frame_count"],
                                         "point_cases": len(points["points"]),
                                         "manifest_sha256": fixture["pack_manifest_sha256"],
                                         "control_frame": frame["statistics"]}
    if capsules:
        checks["metabasite"] = capsules[0]
    if plates and capsules and subsurface and toluca:
        checks["mcp"] = check("mcp", lambda: verify_mcp(binary, model, *plates, *capsules[1:], *subsurface[:2], *toluca[1:]))
    checks["buchan_host_regeneration"] = check(
        "buchan_host_regeneration", lambda: verify_study(binary, stage / "West Buchan", output)
    )
    report = {
        "format": "mantlume-research-verification/1",
        "scope": "Offline CLI and MCP verification of the staged release controls",
        "candidate": candidate,
        "binary_sha256": sha256(binary),
        "host": {"system": platform.system(), "release": platform.release(), "machine": platform.machine()},
        "complete": not failures,
        "checks": {name: result for name, result in checks.items() if result is not None},
        "failures": failures,
    }
    (output / "research-verification.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
    if failures:
        raise SystemExit("Research verification failed\n" + "\n".join(f"{name} — {error}" for name, error in failures.items()))
    print(f"Verified {candidate} on {platform.system()} {platform.machine()}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("staged_controls", type=Path)
    parser.add_argument("new_output_directory", type=Path)
    parser.add_argument("--portable-projects", type=Path,
                        help="Verify v2 Earth project copies and archived planetary projects on this host.")
    args = parser.parse_args()
    portable = args.portable_projects.resolve() if args.portable_projects else None
    verify(args.binary.resolve(), args.staged_controls.resolve(), args.new_output_directory.resolve(), portable)
