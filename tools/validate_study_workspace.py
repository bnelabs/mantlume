#!/usr/bin/env python3
"""Verify the shared study API against locally staged publisher controls."""

import argparse
from copy import deepcopy
from hashlib import sha256
import json
from math import isclose
import os
from pathlib import Path
from shutil import copytree
import subprocess

FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/study-workspace-controls.json"
PROTOCOLS = ("2025-03-26", "2025-06-18", "2025-11-25")


def save(path, payload):
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return path


def records(report, kind):
    return [
        record for layer in report["layers"] for record in layer["records"]
        if record["kind"] == kind
    ]


def verify(binary, source, output, legacy_receipt=None):
    output.mkdir()
    fixture = json.loads(FIXTURE.read_text())
    original_bytes = source.read_bytes()
    original = json.loads(original_bytes)
    env = os.environ.copy()
    paths = [Path(path) for path in env["PALIKOI_ATLAS_PACKS"].split(os.pathsep) if path]
    commands = []

    def cli(*args, failure=None, paths=paths):
        result = subprocess.run(
            [binary, "study", *args],
            env={**env, "PALIKOI_ATLAS_PACKS": os.pathsep.join(map(str, paths))},
            capture_output=True, text=True, encoding="utf-8", timeout=180,
        )
        if failure:
            assert result.returncode == 1 and failure in result.stderr, result
            return result.stderr.strip()
        result.check_returncode()
        return json.loads(result.stdout)

    def read(name, site, radius):
        query = {"body": "Earth", "site": site, "radius_km": radius}
        report = cli("read", save(output / f"{name}-query.json", query))
        save(output / f"{name}.json", report)
        commands.append(("read_study_observations", query, report))
        return report

    def analyze(name, observations, assumptions):
        assumptions_path = save(output / f"{name}-assumptions.json", assumptions)
        report = cli("analyze", output / f"{name}.json", assumptions_path)
        assert report["format"] == "palikoi-study-analysis/1"
        assert report["observations"] == observations and report["assumptions"] == assumptions
        path = save(output / f"{name}-analysis.json", report)
        assert cli("replay", path) == report
        commands.append(("analyze_study_observations", {"observations": observations, "assumptions": assumptions}, report))
        commands.append(("replay_study_run", {"receipt": report}, report))
        return report["result"]

    book = fixture["buchan"]
    location = original["assay"]["location"]
    local = read("buchan25", location, 25)
    region = read("buchan250", location, 250)
    assert not records(local, "heat-flow")
    assert any(row["id"] == book["context_specimen"] for row in records(local, "point"))
    assert any(row["id"] == book["assay"] for row in records(local, "assay"))
    assert any(row["id"] == book["bedrock"] for row in records(local, "polygon"))
    fluxes = records(region, "heat-flow")
    assert len(fluxes) == 3
    assert isclose(fluxes[0]["distance_m"], book["nearest_tested_heat_flow_m"], abs_tol=0.002)

    dorset = fixture["dorset"]
    fossils = read("dorset", dorset["site"], 25)
    collection, = records(fossils, "fossil-collection")
    assert collection["id"] == dorset["collection"] and collection["position_accuracy_m"] is None
    original_collection = collection["record"]["attributes"]["original"]
    assert len(original_collection["source_occurrences"]) == dorset["occurrences"]
    overlap, = fossils["interpretation"]
    assert overlap["polygon_id"] == dorset["survey_unit"]
    assert overlap["overlap_ma"] == dorset["overlap_ma"]
    assert overlap["status"] == "regional-candidate" and overlap["display_chart_edition"] == "2026-06"
    assert cli("replay", output / "dorset.json") == fossils
    commands.append(("replay_study_run", {"receipt": fossils}, fossils))
    prior_fossils = {**fossils, "format": "mantlume-study-observations/1"}
    assert cli("replay", save(output / "legacy-dorset.json", prior_fossils)) == prior_fossils
    correlation = analyze("dorset", fossils, {
        "analysis": "stratigraphic-correlation",
        "collection_id": dorset["collection"], "polygon_id": dorset["survey_unit"],
        "horizon_age_ma": dorset["scenario"], "source": "Hypothetical horizon for the interval-intersection verification.",
    })
    assert correlation["status"] == "age-compatible"
    assert correlation["overlap_ma"] == {"older_ma": 154.8, "younger_ma": 152.0}
    assert isclose(correlation["overlap_span_ma"], dorset["scenario_overlap_span_ma"])
    offset_site = {**dorset["site"], "longitude": dorset["site"]["longitude"] + 0.001}
    assert not read("dorset-nearby", offset_site, 1)["interpretation"]

    balfour = fixture["balfour"]
    field = read("balfour", balfour["site"], 25)
    b, *others = records(field, "heat-flow")
    assert b["id"] == balfour["record"] and b["role"] == "present-day-observation"
    assert b["value"] == balfour["heat_flow_mw_m2"] and b["uncertainty"] == balfour["uncertainty_mw_m2"]
    assert b["units"] == "mW/m²" and b["vertical_reference"] is None and b["age"] is None
    assert isclose(b["canonical_heat_flux"]["value"], 0.0363)
    assert isclose(b["canonical_heat_flux"]["uncertainty_as_reported"], 0.0009)
    assert all(row["uncertainty"] is None for row in others)
    workbook = b["record"]["attributes"]["original"]
    assert workbook["worksheet_row"] == balfour["workbook_row"]
    assert workbook["workbook_sha256"] == balfour["workbook_sha256"]
    assert cli("replay", output / "balfour.json") == field
    commands.append(("replay_study_run", {"receipt": field}, field))
    conductive = analyze("balfour", field, {
        "analysis": "conductive-profile", "record_id": balfour["record"], **balfour["scenario"],
        "source": "Constant conductivity and surface temperature assumed for the numerical control.",
    })
    assert isclose(conductive["gradient_k_per_km"], balfour["gradient_k_per_km"])
    for row, expected, uncertainty in zip(conductive["profile"], balfour["scenario_temperature_c"],
                                           balfour["scenario_flux_uncertainty_c"], strict=True):
        assert isclose(row["temperature_c"], expected)
        assert isclose(row["flux_uncertainty_temperature_c"], uncertainty)

    water = book["sensitivity_water_g_per_100g_dry"]
    preview = cli("preview", source, str(water))
    plan_path = save(output / "buchan-preview.json", preview)
    plan = preview["plan"]
    approval = preview["plan_sha256"]
    assert plan["format"] == "palikoi-study-plan/1"
    assert plan["observed_input"]["identity"] == book["assay"]
    assert plan["change"]["baseline"] == book["baseline_water_g_per_100g_dry"]
    assert plan["change"]["proposed"] == water
    assert plan["context"]["formation"]["code"] == book["bedrock"]
    assert len(plan["pack_pins"]) == 2
    commands.append(("preview_study_run", {"project": original, "water_g_per_100g_dry": water}, preview))
    receipt = cli("execute", source, plan_path, approval)
    assert receipt["format"] == "palikoi-study-receipt/1"
    receipt_path = save(output / "buchan-receipt.json", receipt)
    assert receipt["original_project"] == original and source.read_bytes() == original_bytes
    commands.append(("execute_study_run", {"project": original, "plan": plan, "approved_plan_sha256": approval}, receipt))
    assert cli("replay", receipt_path) == receipt
    commands.append(("replay_study_run", {"receipt": receipt}, receipt))
    seen = receipt["comparison"]
    assert isclose(seen["baseline"]["temperature_c"], book["baseline_peak_temperature_c"], abs_tol=1e-7)
    for side, matched in [("baseline", book["matched_baseline"]), ("revised", book["matched_sensitivity"])]:
        data = seen[side]
        modes = data["observed_presence"]
        assert len(modes) == book["observed_phase_count"]
        assert sum(item["above_threshold"] for item in modes) == matched
        sillimanite = next(phase for phase in modes if phase["observed_flag"] == "Sil")
        assert not sillimanite["above_threshold"] and sillimanite["observed_mode"] is None

    for control in book["additional_sensitivities"]:
        key, proposed = control["input"], control["proposed"]
        tested = cli("preview", source, "--parameter", key, str(proposed))
        tested_path = save(output / f"{key}-preview.json", tested)
        change = tested["plan"]["change"]
        assert change["input"] == key and change["proposed"] == proposed
        assert isclose(change["baseline"], control["baseline"])
        revised = cli("execute", source, tested_path, tested["plan_sha256"])
        expected_setup = deepcopy(original["setup"])
        expected_setup["experiment"][control["section"]][key] = proposed
        expected_setup["experiment"]["equilibrium_model"] = original["simulation"]["equilibrium_model"]
        assert revised["revised_project"]["setup"] == expected_setup
        assert revised["comparison"]["revised"]["maximum_inventory_residual_kg"] < 1e-12
        commands.append(("preview_study_run", {"project": original, "parameter": key, "proposed": proposed}, tested))
        if key == "fe3_fraction":
            commands.append(("execute_study_run", {"project": original, "plan": tested["plan"],
                             "approved_plan_sha256": tested["plan_sha256"]}, revised))
    if legacy_receipt is not None:
        saved = json.loads(legacy_receipt.read_bytes())
        assert saved["format"] == "mantlume-study-receipt/1"
        assert saved["plan"]["format"] == "mantlume-study-plan/1"
        assert cli("replay", legacy_receipt) == saved
        commands.append(("replay_study_run", {"receipt": saved}, saved))

    negatives = {}
    changed_observation = deepcopy(fossils)
    changed_observation["interpretation"][0]["overlap_ma"]["younger_ma"] += 1
    negatives["changed_evidence"] = cli(
        "replay", save(output / "changed-observations.json", changed_observation),
        failure="Study observations differ from replay",
    )
    negatives["missing_packs"] = cli("preview", source, str(water), failure="Install", paths=[])
    negatives["bad_digest"] = cli("execute", source, plan_path, "0"*64, failure="different SHA-256")
    altered = deepcopy(preview)
    altered["plan"]["change"]["proposed"] = 1.1
    negatives["edited_assumption"] = cli(
        "execute", source, save(output / "edited-preview.json", altered), approval, failure="exact study preview",
    )
    wrong = deepcopy(original)
    wrong["setup"]["assay"]["sample_id"] = "43943"
    negatives["wrong_specimen"] = cli(
        "preview", save(output / "wrong-assay.json", wrong), str(water), failure="different sample ID",
    )
    wrong = deepcopy(original)
    wrong["setup"]["experiment"]["format"] = "present-day-conductive-profile"
    negatives["unsupported_model"] = cli(
        "preview", save(output / "wrong-model.json", wrong), str(water), failure="requires a saved coupled",
    )
    changed = next(path for path in paths if path.name == "earth-uk-buchan-observations")
    replacement = output / "changed-pack"
    copytree(changed, replacement)
    with (replacement / "manifest.json").open("ab") as file:
        file.write(b"\n")
    negatives["changed_pack"] = cli(
        "preview", source, str(water), paths=[replacement if path == changed else path for path in paths],
        failure="differs from the saved content pin",
    )

    for protocol in PROTOCOLS:
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": protocol}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
        ]
        for i, (name, args, _) in enumerate(commands, 3):
            messages.append({"jsonrpc": "2.0", "id": i, "method": "tools/call",
                             "params": {"name": name, "arguments": args}})
        exchange = "\n".join(json.dumps(message, ensure_ascii=False) for message in messages) + "\n"
        replied = subprocess.run(
            [binary, "mcp"], input=exchange, env=env, capture_output=True,
            text=True, encoding="utf-8", check=True, timeout=180,
        )
        hello, inventory, *results = map(json.loads, replied.stdout.splitlines())
        assert hello["result"]["protocolVersion"] == protocol
        assert {name for name, *_ in commands} <= {tool["name"] for tool in inventory["result"]["tools"]}
        for answer, (name, _, expected) in zip(results, commands, strict=True):
            assert answer["result"].get("structuredContent") == expected, (protocol, name)
            assert json.loads(answer["result"]["content"][0]["text"]) == expected, (protocol, name)
    path = save(output / "study-verification.json", {
        "format": "mantlume-study-workspace-verification/1",
        "binary_sha256": sha256(binary.read_bytes()).hexdigest(),
        "original_project_sha256": sha256(original_bytes).hexdigest(),
        "preview_sha256": approval,
        "dorset_collection": collection["id"],
        "balfour_record": b["id"],
        "dorset_correlation": correlation,
        "balfour_conductive_profile": conductive,
        "replayed_legacy_receipt": legacy_receipt is not None,
        "buchan_comparison": seen,
        "protocols": PROTOCOLS,
        "matched_calls_per_protocol": len(commands),
        "rejected_controls": negatives,
    })
    print(f"Verified three linked studies and {len(commands)} matched calls in {len(PROTOCOLS)} MCP editions. {path}")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("binary", type=Path)
    args.add_argument("buchan_project", type=Path)
    args.add_argument("new_output_directory", type=Path)
    args.add_argument("--legacy-receipt", type=Path, help="A prior alpha's approved Mantlume Study receipt")
    a = args.parse_args()
    verify(a.binary.resolve(), a.buchan_project.resolve(), a.new_output_directory.resolve(), a.legacy_receipt)
