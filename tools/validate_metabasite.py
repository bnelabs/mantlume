#!/usr/bin/env python3
"""Compare the offline Acebuches grid with capsule observations and off-grid equilibria."""

import argparse
import json
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
THRESHOLD_WT_PERCENT = 0.10


def run(binary, request):
    return json.loads(subprocess.check_output([binary, "experiment", request]))


def at_threshold(phases):
    return {phase["code"]: phase for phase in phases if phase["wt_percent"] >= THRESHOLD_WT_PERCENT}


def field_report(binary, output):
    fixture = json.loads((ROOT / "tests/fixtures/acebuches-lopez-castro.json").read_text())
    result = run(binary, ROOT / "examples/acebuches-metabasite-path.json")
    (output / "acebuches-path-result.json").write_text(json.dumps(result, indent=2) + "\n")
    comparisons = []
    for field, state in zip(fixture["runs"], result["frames"], strict=True):
        phases = at_threshold(state["phases"])
        assert state["max_bulk_balance_residual_wt_percent"] < 2e-4
        comparison = {"run": field["id"], "pressure_gpa": state["pressure_gpa"],
                      "temperature_c": state["temperature_c"], "observations": field,
                      "modeled_melt_vol_percent": state["melt_vol_percent"],
                      "modeled_vol_percent": {code: phase["vol_percent"] for code, phase in phases.items()},
                      "missing_reported_phases": sorted(set(field["resolved_phases"]) - phases.keys()),
                      "present_despite_reported_absence": sorted(set(field.get("absent_target_phases", ())) & phases.keys()),
                      "additional_modeled_phases": sorted(phases.keys() - set(field["resolved_phases"])),
                      "composition_residuals_dry_wt_points": {}}
        for code, measured in field["microprobe_wt_percent"].items():
            if code in phases:
                model = phases[code]["phase_composition_wt_percent"]
                model_total = sum(model[name] for name in measured)
                measured_total = sum(measured.values())
                comparison["composition_residuals_dry_wt_points"][code] = {
                    name: 100.0 * (model[name] / model_total - value / measured_total)
                    for name, value in measured.items()
                }
        comparisons.append(comparison)
    return {"source": fixture["source"], "comparison_basis": "Mapped phases at ≥0.10 wt%; volume fractions include melt.",
            "runs": comparisons}


def numerical_report(binary, probes, output, bulk_reference="acebuches-amphibolite"):
    positives = boundaries = disagreements = unresolved_reference = 0
    max_wt = max_vol = 0.0
    probe_request = output / "off-grid-requests.json"
    for start in range(0, len(probes), 10):
        batch = probes[start:start + 10]
        knots = [{"name": "off-grid check", "elapsed_myr": n,
                  "pressure_gpa": p["pressure_gpa"], "temperature_c": p["temperature_c"]}
                 for n, p in enumerate(batch)]
        probe_request.write_text(json.dumps({"format": "mantlume-metabasite-path/1",
                                    "bulk_reference": bulk_reference, "steps_per_segment": 1,
                                    "path": {"source": "Direct MAGEMin 2.1.0 off-grid comparisons", "knots": knots}}))
        frames = run(binary, probe_request)["frames"]
        for target, frame in zip(batch, frames, strict=True):
            assert (frame["pressure_gpa"], frame["temperature_c"]) == (target["pressure_gpa"], target["temperature_c"])
            direct = target["phases"]
            reference = {code: 100.0 * sum(values[:11]) for code, values in direct.items()
                         if 100.0 * sum(values[:11]) >= THRESHOLD_WT_PERCENT}
            if frame["equilibrium"] == "phase-boundary":
                boundaries += 1
                candidates = [{code for code, wt in node["phase_wt_percent"].items() if wt >= THRESHOLD_WT_PERCENT}
                              for node in frame["reference_support"]]
                unresolved_reference += not any(reference.keys() == candidate for candidate in candidates)
                continue
            modeled = at_threshold(frame["phases"])
            if reference.keys() != modeled.keys():
                disagreements += 1
                continue
            positives += 1
            total_volume = sum(values[-1] for values in direct.values())
            for code, wt in reference.items():
                max_wt = max(max_wt, abs(wt - modeled[code]["wt_percent"]))
                volume = 100.0 * direct[code][-1] / total_volume
                max_vol = max(max_vol, abs(volume - modeled[code]["vol_percent"]))
    probe_request.unlink()
    return {"points": len(probes), "agreed_assemblages": positives, "reported_phase_boundary": boundaries,
            "disagreements_on_resolved_frames": disagreements, "boundary_without_matching_corner": unresolved_reference,
            "maximum_agreed_phase_wt_points": max_wt,
            "maximum_agreed_phase_vol_points": max_vol}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("reference_probes", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    field = field_report(args.binary.resolve(), args.output)
    comparison = numerical_report(args.binary.resolve(), json.loads(args.reference_probes.read_text()), args.output)
    (args.output / "metabasite-verification.json").write_text(json.dumps({"experiment": field, "numerical": comparison}, indent=2) + "\n")
    print(json.dumps(comparison, indent=2))
