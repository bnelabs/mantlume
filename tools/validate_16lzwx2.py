#!/usr/bin/env python3
"""Quantify published capsule comparisons and independent input sensitivities."""

import argparse
import json
from pathlib import Path
from statistics import mean

from local_reference import required_reference
from prepare_metabasite_equilibria import (
    COMPONENTS,
    prepare_weights,
    run_reference,
    starting_water_from_amphibole,
)
from validate_metabasite import ROOT, THRESHOLD_WT_PERCENT, numerical_report, run


def condensed_modes(masses):
    total = sum(value for code, value in masses.items() if code != "H2O")
    return {code: 100 * value / total for code, value in masses.items() if code != "H2O"}


def phase_chemistry(capsule, phases, detected, columns):
    comparisons = []
    for observed in capsule["compositions"]:
        code = observed["phase"]
        if code not in detected:
            continue
        model = phases[code]["phase_composition_wt_percent"]
        measured = {oxide: amount for oxide, amount in zip(columns, observed["mean"], strict=True)
                    if amount is not None and oxide in model and oxide not in {"MnO", "P2O5", "O", "H2O"}}
        model_total = sum(model[oxide] for oxide in measured)
        observed_total = sum(measured.values())
        residuals = {oxide: 100 * (model[oxide] / model_total - amount / observed_total)
                     for oxide, amount in measured.items()}
        comparisons.append({"phase": code, "population": observed["population"], "analyses": observed["n"],
                            "difference_dry_wt_percentage_points": residuals,
                            "mean_absolute_difference_dry_wt_percentage_points": mean(map(abs, residuals.values()))})
    return comparisons


def capsule_report(result, fixture):
    assert result["experimental_reference"] == {key: value for key, value in fixture.items() if key != "runs"}
    comparisons = []
    frames = [frame for frame in result["frames"] if "experimental_capsule" in frame]
    for frame, capsule in zip(frames, fixture["runs"], strict=True):
        assert frame["experimental_capsule"] == capsule
        assert frame["max_bulk_balance_residual_wt_percent"] < 2e-4
        phases = {phase["code"]: phase for phase in frame["phases"]}
        modeled = condensed_modes({code: phase["wt_percent"] for code, phase in phases.items()})
        observed = capsule["modes"]
        detected = {code for code, value in modeled.items() if value >= THRESHOLD_WT_PERCENT}
        encoded_melt = frame["condensed_melt_wt_percent"]
        assert abs(encoded_melt - modeled.get("liq", 0.0)) < 1e-9
        chemistry = phase_chemistry(capsule, phases, detected, fixture["probe_oxide_columns"])
        held_out = capsule["role"] == "held-out melting run"
        no_detected_melt = "liq" in capsule["reported_absent"]
        assert ("liq" in observed) != no_detected_melt
        target = set(observed)
        trace = set(capsule["present_unquantified"])
        absent = set(capsule["reported_absent"])
        comparisons.append({
            "run": capsule["id"], "role": capsule["role"], "temperature_c": capsule["temperature_c"],
            "pressure_gpa": capsule["pressure_gpa"], "held_out": held_out,
            "measured_melt_wt_percent": observed.get("liq", [None])[0],
            "measured_melt_sd_wt_percent": observed.get("liq", [None, None])[1],
            "melt_reported_absent": no_detected_melt, "modeled_melt_wt_percent": encoded_melt,
            "modeled_condensed_modes_wt_percent": modeled,
            "reported_modes_wt_percent_and_sd": observed,
            "difference_mode_wt_percentage_points": {code: modeled.get(code, 0.0) - values[0]
                                                    for code, values in observed.items()},
            "missing_quantified_phases": sorted(target - detected),
            "present_despite_reported_absence": sorted(absent & detected),
            "unquantified_trace_phases_missing_at_model_threshold": sorted(trace - detected),
            "model_phases_without_reported_status": sorted(detected - target - trace - absent),
            "modeled_glass_h2o_wt_percent": phases.get("liq", {}).get("phase_composition_wt_percent", {}).get("H2O"),
            "measured_glass_h2o_by_difference_wt_percent": capsule.get("glass_h2o_by_difference_wt_percent"),
            "chemistry": chemistry,
        })
    return comparisons


def input_sensitivity(sampler, fixture, comparisons, assumptions):
    points = [(capsule["pressure_gpa"], capsule["temperature_c"]) for capsule in fixture["runs"]]
    bulk = fixture["reported_bulk_wt_percent"]
    water = starting_water_from_amphibole(fixture)
    ferric = assumptions["ferric_fraction_of_total_iron"]
    assert abs(water - assumptions["water_g_per_100g_dry_modeled"]) < 1e-12
    cases = [(water, ferric, 0), (water - 0.4, ferric, 0), (water + 0.4, ferric, 0),
             (water, 0.05, 0), (water, 0.20, 0), (water, ferric, -10), (water, ferric, 10)]
    sensitivities = []
    for water_case, ferric_case, thermal_offset in cases:
        states = run_reference(sampler, prepare_weights(bulk, water_case, ferric_case),
                               [(pressure, t + thermal_offset) for pressure, t in points])
        melt_modes = []
        for comparison, state in zip(comparisons, states, strict=True):
            modes = condensed_modes({code: sum(values[:len(COMPONENTS)]) for code, values in state.items()})
            melt = modes.get("liq", 0.0)
            if (water_case, ferric_case, thermal_offset) == cases[0]:
                assert abs(melt - comparison["modeled_melt_wt_percent"]) < 2e-5
            melt_modes.append({"run": comparison["run"], "modeled_condensed_melt_wt_percent": melt,
                               "difference_from_nominal_wt_percentage_points": melt - comparison["modeled_melt_wt_percent"]})
        sensitivities.append({"water_g_per_100g_dry_modeled": water_case, "ferric_fraction": ferric_case,
                              "thermal_offset_c": thermal_offset, "melt_modes": melt_modes})
    return sensitivities


def validate(binary, sampler, probes, output):
    fixture = json.loads(required_reference("16lzwx2-wang.json").read_text())
    result = run(binary, ROOT / "examples/16lzwx2-metabasite-path.json")
    comparisons = capsule_report(result, fixture)
    residuals = [capsule["difference_mode_wt_percentage_points"]["liq"]
                 for capsule in comparisons if capsule["held_out"]]
    summary = {
        "held_out_measured_melt_runs": len(residuals),
        "melt_mean_signed_difference_wt_percentage_points": mean(residuals),
        "melt_mean_absolute_difference_wt_percentage_points": mean(map(abs, residuals)),
        "melt_maximum_absolute_difference_wt_percentage_points": max(map(abs, residuals)),
        "melt_runs_within_one_reported_sd": sum(
            abs(row["difference_mode_wt_percentage_points"]["liq"]) <= row["measured_melt_sd_wt_percent"]
            for row in comparisons if row["held_out"]),
    }
    report = {
        "format": "mantlume-capsule-verification/1", "app_version": result["app_version"],
        "model": result["model"], "bulk": result["bulk"], "experimental_reference": result["experimental_reference"],
        "method": {
            "modes": "Model mass renormalized over condensed phases. Published BSE-derived mass modes are unchanged.",
            "threshold_wt_percent": THRESHOLD_WT_PERCENT,
            "chemistry": "Model and measured chemistry renormalized on each analysis's common detected dry oxides.",
            "uncertainty": "Reported mode errors are one standard deviation. Glass water by difference is diagnostic.",
            "sensitivity": "Direct calculations change one assumed input at a time. These are neither confidence intervals nor fitted cases.",
        },
        "summary": summary, "capsules": comparisons,
        "interpolation": numerical_report(binary, probes, output, result["bulk"]["id"]),
        "input_sensitivity": input_sensitivity(sampler, fixture, comparisons, result["bulk"]["assumptions"]),
    }
    (output / "16lzwx2-path-result.json").write_text(json.dumps(result, indent=2) + "\n")
    (output / "16lzwx2-verification.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({**summary, "interpolation": report["interpolation"]}, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("sampler", type=Path)
    parser.add_argument("reference_probes", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    validate(args.binary.resolve(), args.sampler.resolve(), json.loads(args.reference_probes.read_text()), args.output)
