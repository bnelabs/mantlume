#!/usr/bin/env python3
"""Replay the checksummed Earth, Apollo and Gale releases with a candidate binary."""

import argparse
import csv
import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path


CONTROLS = (
    ("v0.2.0", "whetstone-g2-project", "earth-ontario-grenville"),
    ("v0.2.1", "apollo-15555", "moon-apollo15-hadley"),
    ("v0.2.1", "gale-jake-m", "mars-gale-bradbury"),
    ("v0.5.0", "whetstone-g2-project", "earth-ontario-grenville"),
    ("v0.5.0", "whetstone-g2-warm-boundary-project", "earth-ontario-grenville"),
)


def read_json(path):
    return json.loads(path.read_bytes())


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def science(document):
    # App version is a property of the replay installation. The other fields retain their values.
    simulation = {key: value for key, value in document["simulation"].items() if key != "app_version"}
    return {**document, "simulation": simulation}


def check_tables(run, source, output, project):
    frames = project["simulation"]["frames"]
    tables = {}
    for table in ("trajectory", "phases", "components"):
        target = output / f"{source.stem}-{table}.csv"
        run("export-transect", source, "--table", table, target)
        with target.open(newline="") as stream:
            tables[table] = list(csv.DictReader(stream))
    for index, (row, frame) in enumerate(zip(tables["trajectory"], frames, strict=True)):
        assert int(row["step_index"]) == index and row["equilibrium"] == frame["equilibrium"]
        assert row["phase_codes"].split("|") == frame["assemblage"]
        for key in ("elapsed_myr", "age_ma", "depth_km", "vertical_velocity_km_myr", "pressure_gpa", "temperature_c"):
            assert float(row[key]) == frame[key], (source, index, key)
        assert float(row["bulk_before_extraction_kg_per_initial_kg"]) == frame["bulk_kg_before_extraction"]
        inventory = frame["inventory_after_extraction"]
        for column, key in (("retained", "retained"), ("cumulative_fluid", "extracted_fluid"), ("cumulative_melt", "extracted_melt")):
            assert float(row[column + "_kg_per_initial_kg"]) == inventory["total_" + key + "_kg"]

    phases = [(index, frame["equilibrium"], phase) for index, frame in enumerate(frames) for phase in frame["phases"]]
    for row, (index, status, phase) in zip(tables["phases"], phases, strict=True):
        assert (int(row["step_index"]), row["equilibrium"], row["phase_code"]) == (index, status, phase["code"])
        assert row["phase_name"] == phase["name"]
        for key in ("wt_percent", "volume_cm3_per_100g_bulk", "solid_vol_percent"):
            cell = row[key + "_before_extraction"]
            assert (float(cell) if cell else None) == phase[key]

    components = [(i, frame, code) for i, frame in enumerate(frames) for code in sorted(frame["assembled_bulk_wt_percent"])]
    for row, (index, frame, code) in zip(tables["components"], components, strict=True):
        assert (int(row["step_index"]), row["equilibrium"], row["component_code"]) == (index, frame["equilibrium"], code)
        inventory = frame["inventory_after_extraction"]
        values = {
            "bulk_before_extraction_wt_percent": frame["assembled_bulk_wt_percent"],
            "initial_kg_per_initial_kg": inventory["initial"],
            "retained_after_extraction_kg_per_initial_kg": inventory["retained"],
            "fluid_this_step_kg_per_initial_kg": frame["fluid_extracted_this_step"],
            "melt_this_step_kg_per_initial_kg": frame["melt_extracted_this_step"],
            "cumulative_fluid_after_extraction_kg_per_initial_kg": inventory["extracted_fluid"],
            "cumulative_melt_after_extraction_kg_per_initial_kg": inventory["extracted_melt"],
            "inventory_residual_kg_per_initial_kg": inventory["residual"],
        }
        assert all(float(row[key]) == expected[code] for key, expected in values.items())
    melt = frames[-1]["inventory_after_extraction"]["total_extracted_melt_kg"]
    return {"row_counts": {name: len(rows) for name, rows in tables.items()}, "final_melt_kg_per_initial_kg": melt}


def validate(binary, controls, output, planetary_only=False):
    def run(*args, packs, error=None):
        process = subprocess.run([binary, "project", *args], text=True, capture_output=True,
                                 env=dict(os.environ, MANTLUME_ATLAS_PACKS=str(packs)))
        if error is None:
            if process.returncode:
                raise RuntimeError(f"project {args[0]} {args[1]} failed: {process.stderr.strip()}")
        else:
            assert process.returncode and error in process.stderr, process.stderr
        return process.stderr.strip()

    cases = {}
    for version, name, pack_id in CONTROLS:
        if planetary_only and version != "v0.2.1":
            continue
        directory = controls / version
        source = directory / f"{name}.json"
        pack = directory / pack_id
        release_digests = dict((name, digest) for digest, name in map(str.split, (directory / "SHA256SUMS.txt").read_text().splitlines()))
        for file in (source, directory / (pack_id + ".tar.gz")):
            assert sha256(file) == release_digests[file.name], file
        case = output / f"{version}-{name}"
        case.mkdir(exist_ok=True)
        replay, migrated, pinned_replay = (case / file for file in ("replay.json", "pinned.json", "pinned-replay.json"))
        run("open", source, replay, packs=pack)
        run("migrate", source, migrated, packs=pack)
        run("open", migrated, pinned_replay, packs=pack)
        assert migrated.read_bytes() == pinned_replay.read_bytes()
        original = read_json(source)
        replayed = read_json(replay)
        assert science(original) == science(replayed)
        newer = read_json(migrated)
        pin, = newer.pop("pack_pins")
        assert newer["format"] == "mantlume-project/2"
        newer["format"] = "mantlume-project/1"
        assert newer == replayed
        manifest = pack / "manifest.json"
        assert pin["manifest_sha256"] == sha256(manifest)
        assert pin["layers"] == {layer["id"]: sha256(pack / layer["file"]) for layer in read_json(manifest)["layers"]}
        evidence = {"release_project_sha256": sha256(source), "migrated_project_sha256": sha256(migrated), "pinned_layer_count": len(pin["layers"])}
        if version == "v0.5.0":
            def export(*args):
                return run(*args, packs=pack)
            tables = check_tables(export, source, case, original)
            assert (tables["final_melt_kg_per_initial_kg"] > 0) == ("warm-boundary" in name)
            evidence["transect_tables"] = tables
        cases[case.name] = evidence

    diagnostics = {} if planetary_only else check_diagnostics(run, controls, output)
    report = {"candidate": subprocess.check_output([binary, "--version"], text=True).strip(), "release_controls": cases, "negative_controls": diagnostics}
    (output / "project-replay-verification.json").write_text(json.dumps(report, indent=2) + "\n")


def check_diagnostics(run, controls, output):
    directory = controls / "v0.5.0"
    pack = directory / "earth-ontario-grenville"
    source = directory / "whetstone-g2-project.json"
    required = output / "v0.5.0-whetstone-g2-project" / "pinned.json"
    altered = output / "changes"
    altered.mkdir(exist_ok=True)
    changed_pack = shutil.copytree(pack, altered / pack.name, dirs_exist_ok=True)
    layer = changed_pack / "bedrock-units.mlv"
    original = layer.read_bytes()
    assert b'"label":"Flinton Group"' in original
    layer.write_bytes(original.replace(b'"label":"Flinton Group"', b'"label":"flinton Group"'))
    changed_result = altered / "changed-result.json"
    project = read_json(required)
    project["simulation"]["frames"][12]["temperature_c"] += 1.0
    changed_result.write_text(json.dumps(project))
    return {
        "missing_pack": run("open", required, packs="", error="Install the Earth atlas pack earth-ontario-grenville"),
        "changed_legacy_survey": run("open", source, packs=changed_pack, error="/formation/name"),
        "changed_pinned_layer": run("open", required, packs=changed_pack, error="/layers/bedrock-units"),
        "changed_result": run("export-transect", changed_result, "--table", "phases", packs=pack, error="/simulation/frames/12/temperature_c"),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("release_controls", type=Path, help="Directory with verified and extracted release assets in their tag subdirectories.")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    validate(args.binary.resolve(), args.release_controls, args.output)
