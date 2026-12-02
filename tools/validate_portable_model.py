#!/usr/bin/env python3
"""Create verified v2 project copies on the archive host or replay them on another host."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

from validate_project_replay import CONTROLS, check_tables, read_json, science, sha256


PORTABLE = "metapelite-gibbs-minimization/v2"
ROOT = Path(__file__).resolve().parents[1]


def controls(stage):
    for tag, name, pack in CONTROLS:
        if not name.startswith("whetstone"):
            continue
        directory = stage / "controls" / tag
        source = directory / f"{name}.json"
        digests = dict((name, digest) for digest, name in
                       map(str.split, (directory / "SHA256SUMS.txt").read_text().splitlines()))
        assert digests[source.name] == sha256(source)
        yield f"{tag}-{name}", source, [directory / pack]
    study = stage / "West Buchan"
    yield "west-buchan", study / "buchan-kinnairdy-project.json", [
        study / "earth-uk-bgs-625k", study / "earth-uk-buchan-observations",
    ]


def cli(binary, packs, *args, expected_error=None):
    env = dict(os.environ, MANTLUME_ATLAS_PACKS=os.pathsep.join(map(str, packs)))
    run = subprocess.run([binary, *map(str, args)], env=env, text=True, capture_output=True)
    if expected_error is not None:
        assert run.returncode != 0 and expected_error in run.stderr, run.stderr
    elif run.returncode:
        raise RuntimeError(f"{args[:2]} failed: {run.stderr.strip()}")
    return run.stdout


def verify(binary, stage, portable, output, from_archive):
    output.mkdir(parents=True)
    if from_archive:
        portable.mkdir(parents=True)
    report = {}
    reference = read_json(ROOT / "tests/fixtures/portable-metapelite-v2-replay.json")
    reference_cases = {case["name"]: case for case in reference["cases"]}
    for name, source, packs in controls(stage):
        folder = output / name
        folder.mkdir()
        replay = folder / "replay.json"
        target = portable / f"{name}.json"
        if from_archive:
            digest = sha256(source)
            migration = json.loads(cli(binary, packs, "project", "upgrade-model", source, target))
            assert migration["source_sha256"] == sha256(source) == digest
            assert migration["portable_sha256"] == sha256(target)
            cli(binary, packs, "project", "upgrade-model", source, target,
                expected_error="Choose a new project output path.")
            assert migration["portable_sha256"] == sha256(target)
            (portable / f"{name}-upgrade.json").write_text(json.dumps(migration, indent=2) + "\n")
        migration = read_json(portable / f"{name}-upgrade.json")
        assert migration["portable_sha256"] == sha256(target) and migration["source_sha256"] == sha256(source)
        doc = read_json(target)
        assert doc["setup"]["experiment"]["equilibrium_model"] == PORTABLE
        assert doc["format"] == "mantlume-project/2"
        expected = reference_cases[name]
        assert migration["source_sha256"] == expected["source_project_sha256"]
        normalized = json.dumps(science(doc), ensure_ascii=False, sort_keys=True,
                                separators=(",", ":"), allow_nan=False)
        assert hashlib.sha256(normalized.encode()).hexdigest() == expected["portable_document_sha256_without_app_version"], name
        cli(binary, packs, "project", "open", target, replay)
        assert replay.read_bytes() == target.read_bytes(), name
        computed = folder / "fresh.json"
        setup = folder / "setup.json"
        setup.write_text(json.dumps(doc["setup"]))
        cli(binary, packs, "project", "save", setup, computed)
        assert computed.read_bytes() == target.read_bytes(), name
        if doc["simulation"]["format"] == "mantlume-coupled-transect-result/1":
            table_result = check_tables(lambda *args: cli(binary, packs, "project", *args),
                                        target, folder, doc)
        else:
            table_result = None
        changed = folder / "changed.json"
        doc["setup"]["experiment"]["equilibrium_model"] = "metapelite-gibbs-minimization/v1"
        changed.write_text(json.dumps(doc))
        cli(binary, packs, "project", "open", changed, expected_error="differs from the saved result")
        report[name] = {
            "portable_sha256": sha256(target), "archive_comparison": migration["changes"],
            "transect_tables": table_result,
        }
    model_profiles = {}
    example = ROOT / "examples/metapelite-path.json"
    for model in (PORTABLE, "metapelite-gibbs-minimization/v1"):
        request = read_json(example)
        request["equilibrium_model"] = model
        source = output / ("path-" + model[-2:] + ".json")
        source.write_text(json.dumps(request))
        result = json.loads(cli(binary, [], "experiment", source))
        assert result["model"] == model
        req = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
               "params": {"name": "run_metapelite_path", "arguments": {"experiment": request}}}
        reply = subprocess.run([binary, "mcp"], input=json.dumps(req) + "\n", text=True,
                               capture_output=True, check=True)
        content = json.loads(reply.stdout)["result"]["structuredContent"]
        assert content == result
        model_profiles[model] = len(result["frames"])
    result = {"format": "mantlume-portable-model-verification/1", "projects": report,
              "standalone_cli_mcp_controls": model_profiles}
    (output / "portable-model-verification.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("stage", type=Path)
    parser.add_argument("portable", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--from-archive", action="store_true")
    args = parser.parse_args()
    verify(args.binary.resolve(), args.stage.resolve(), args.portable.resolve(),
           args.output.resolve(), args.from_archive)
