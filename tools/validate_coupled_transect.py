#!/usr/bin/env python3
"""Replay the Whetstone transect and verify pressure, extraction and refinement."""

import argparse
import copy
import hashlib
import json
import math
import os
import re
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
RESERVOIRS = ("extracted_fluid", "extracted_melt")
MASS_TOLERANCE_KG = 1e-12


def write_json(path, document):
    path.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")
    return path


def check_history(result):
    """Recompute pressure from the layer geometry and the mass ledger from phase chemistry."""
    request = result["request"]
    rates = request["extraction"]
    layers = request["overburden"]["layers"]
    layer_tops = [0, *(layer["base_km"] for layer in layers[:-1])]
    initial = result["final_inventory"]["initial"]
    prepared = result["bulk_preparation"]["modeled_wet_bulk_wt_percent"]
    assert abs(math.fsum(initial.values()) - 1) < MASS_TOLERANCE_KG
    assert all(abs(initial[key] - prepared[key] / 100) < MASS_TOLERANCE_KG for key in initial)
    retained = dict(initial)
    cumulative = {reservoir: {key: [] for key in initial} for reservoir in RESERVOIRS}
    previous_time = 0
    pressure_error = ledger_error = phase_error = 0
    first_melt = None
    maximum_melt_wt = 0

    for frame in result["frames"]:
        assert frame["equilibrium"] == "solved"
        depth = frame["depth_km"]
        overburden = math.fsum(
            max(0, min(depth, layer["base_km"]) - top) * layer["density_kg_m3"]
            for top, layer in zip(layer_tops, layers, strict=True)
        )
        pressure_error = max(pressure_error, abs(frame["pressure_gpa"] - (0.0001 + 9.80665e-6 * overburden)))
        elapsed = frame["elapsed_myr"] - previous_time
        parcel = math.fsum(retained.values())
        assert abs(frame["bulk_kg_before_extraction"] - parcel) < MASS_TOLERANCE_KG
        phases = {phase["code"]: phase for phase in frame["phases"]}
        if "liq" in phases:
            if first_melt is None:
                first_melt = frame["elapsed_myr"]
            maximum_melt_wt = max(maximum_melt_wt, phases["liq"]["wt_percent"])
        inventory = frame["inventory_after_extraction"]
        for key, starting in initial.items():
            bulk_wt = frame["assembled_bulk_wt_percent"][key]
            assert abs(bulk_wt / 100 * parcel - retained[key]) < MASS_TOLERANCE_KG
            phase_wt = math.fsum(phase["component_mass_g_per_100g_bulk"][key] for phase in phases.values())
            phase_error = max(phase_error, abs(phase_wt - bulk_wt))
            for name, code in (("fluid", "H2O"), ("melt", "liq")):
                fraction = 1 - math.exp(-rates[name + "_rate_per_myr"] * elapsed)
                phase_wt = phases[code]["component_mass_g_per_100g_bulk"][key] if code in phases else 0
                removed = parcel * fraction * phase_wt / 100
                assert abs(frame[name + "_extracted_this_step"][key] - removed) < MASS_TOLERANCE_KG
                cumulative["extracted_" + name][key].append(removed)
            fluid, melt = (math.fsum(cumulative[pool][key]) for pool in RESERVOIRS)
            retained[key] = math.fsum((starting, -fluid, -melt))
            assert key == "O" or inventory["retained"][key] >= 0
            assert abs(inventory["retained"][key] - retained[key]) < MASS_TOLERANCE_KG
            assert abs(inventory["extracted_fluid"][key] - fluid) < MASS_TOLERANCE_KG
            assert abs(inventory["extracted_melt"][key] - melt) < MASS_TOLERANCE_KG
            ledger_error = max(ledger_error, abs(math.fsum((
                starting, -inventory["retained"][key],
                -inventory["extracted_fluid"][key], -inventory["extracted_melt"][key],
            ))))
        previous_time = frame["elapsed_myr"]
    assert pressure_error < 1e-12
    assert ledger_error < MASS_TOLERANCE_KG
    assert phase_error < 2e-7
    final = result["final_inventory"]
    assert final == result["frames"][-1]["inventory_after_extraction"]
    pool_totals = {pool: math.fsum(final[pool].values()) for pool in ("retained", *RESERVOIRS)}
    for pool, total in pool_totals.items():
        assert abs(total - final["total_" + pool + "_kg"]) < MASS_TOLERANCE_KG
    assert result["search_limit_frames"] == 0
    peak = max(result["frames"], key=lambda frame: frame["temperature_c"])
    return {
        "frames": len(result["frames"]),
        "model": result["model"],
        "thermal_method": result["thermal_method"],
        "peak_elapsed_myr": peak["elapsed_myr"],
        "peak_pressure_gpa": max(frame["pressure_gpa"] for frame in result["frames"]),
        "pressure_at_peak_temperature_gpa": peak["pressure_gpa"],
        "peak_temperature_c": peak["temperature_c"],
        "first_melt_myr": first_melt,
        "largest_melt_wt_percent_before_extraction": maximum_melt_wt,
        "search_limit_frames": result["search_limit_frames"],
        "maximum_pressure_error_gpa": pressure_error,
        "maximum_equilibrium_component_error_wt_percent": phase_error,
        "maximum_ledger_residual_kg_per_initial_kg": ledger_error,
        **{pool + "_g_per_initial_kg": 1000 * total for pool, total in pool_totals.items()},
    }


def thermal_benchmarks(path):
    log = path.read_text()
    sine = re.search(r"Thermal sine benchmark maximum errors in C: (\[[^\n]+\])", log)
    advection = re.findall(r"Steady advective benchmark at ([-+][0-9.]+) km/Myr, maximum error ([0-9.]+) C", log)
    passed = re.search(r"test result: ok\. (\d+) passed; 0 failed", log)
    assert sine and len(advection) == 2 and passed, "Provide the passing Rust test log with --nocapture."
    return {
        "rust_tests_passed": int(passed[1]),
        "conductive_sine_wave": {
            "cells": 192, "elapsed_myr": 8, "step_myr": [0.25, 0.125, 0.0625],
            "max_absolute_error_c": json.loads(sine[1]),
        },
        "steady_advective_exponential": {
            "cells": 192, "elapsed_myr": 10, "step_myr": 0.125,
            "max_absolute_error_c_by_velocity_km_myr": {speed: float(error) for speed, error in advection},
        },
    }


def max_common_temperature_delta(a, b):
    times_a = {frame["elapsed_myr"]: frame["temperature_c"] for frame in a["frames"]}
    times_b = {frame["elapsed_myr"]: frame["temperature_c"] for frame in b["frames"]}
    common = times_a.keys() & times_b.keys()
    assert len(common) >= 56
    return max(abs(times_a[t] - times_b[t]) for t in common)


def validate(binary, pack, output, test_log):
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MANTLUME_ATLAS_PACKS=str(pack))

    def run(*arguments):
        return subprocess.check_output([binary, *map(str, arguments)], env=env)

    def calculate(setup, name, replay=False):
        setup_path = write_json(output / f"{name}-setup.json", setup)
        saved = output / f"{name}-project.json"
        run("project", "save", setup_path, saved)
        if replay:
            reopened = output / f"{name}-replayed.json"
            run("project", "open", saved, reopened)
            assert saved.read_bytes() == reopened.read_bytes(), name
        project = json.loads(saved.read_bytes())
        assert project["formation"]["feature_id"] == 67580
        assert project["formation"]["code"] == "2011_OGS_FID_020490"
        assert project["assay"]["record"]["attributes"]["assay"]["sample_id"] == "JFW-26"
        result = project["simulation"]
        summary = check_history(result)
        if replay:
            summary["reopened_project_sha256"] = hashlib.sha256(saved.read_bytes()).hexdigest()
        return result, summary

    setup = json.loads((ROOT / "examples/whetstone-g2-coupled-setup.json").read_bytes())
    field, field_summary = calculate(setup, "whetstone-g2", replay=True)
    assert abs(field_summary["peak_pressure_gpa"] - 0.75) < 0.015
    assert abs(field_summary["peak_temperature_c"] - 620) < 3
    assert field_summary["extracted_fluid_g_per_initial_kg"] > 0
    assert field_summary["extracted_melt_g_per_initial_kg"] == 0

    warm = copy.deepcopy(setup)
    warm["title"] = "Whetstone Lake layer 3 warmer basal boundary sensitivity"
    col = warm["experiment"]["thermal_column"]
    col["base_temperature_c"] = 1180
    col["source"] = "Heat transport with the reference scenario's material parameters and a 160 °C higher basal boundary. This contrasts drainage response at the same prescribed burial depths and rates. https://doi.org/10.1093/petrology/25.4.894"
    warmer, warm_summary = calculate(warm, "whetstone-g2-warm-boundary", replay=True)
    assert warm_summary["extracted_fluid_g_per_initial_kg"] > 0
    assert warm_summary["extracted_melt_g_per_initial_kg"] > 0
    request = write_json(output / "warm-bound-experiment.json", warmer["request"])
    assert json.loads(run("experiment", request)) == warmer

    refinements = []
    previous = None
    for thermal_step, equilibrium_step in ((0.5, 1), (0.25, 1), (0.125, 1), (0.125, 0.5), (0.125, 0.25), (0.125, 0.125)):
        if (thermal_step, equilibrium_step) == (0.25, 1):
            result, summary = warmer, dict(warm_summary)
        else:
            history = warm["experiment"]["burial_history"]
            history["maximum_thermal_step_myr"] = thermal_step
            history["maximum_equilibrium_step_myr"] = equilibrium_step
            result, summary = calculate(warm, f"warm-steps-{thermal_step}-{equilibrium_step}")
        if previous is not None:
            change = max_common_temperature_delta(previous, result)
            if equilibrium_step < 1:
                assert change < 1e-9
            summary["maximum_temperature_delta_from_previous_at_shared_times_c"] = change
        summary.update(thermal_step_myr=thermal_step, equilibrium_step_myr=equilibrium_step)
        refinements.append(summary)
        previous = result
    key = "maximum_temperature_delta_from_previous_at_shared_times_c"
    assert refinements[2][key] < 0.6 * refinements[1][key]

    report = {
        "format": "mantlume-coupled-transect-verification/1",
        "app_version": field["app_version"],
        "sample_id": "JFW-26",
        "equilibrium_model": field["equilibrium_model"],
        "analytic_benchmarks": thermal_benchmarks(test_log),
        "field_reference": field_summary,
        "warmer_boundary_sensitivity": warm_summary,
        "warmer_boundary_step_refinement": refinements,
    }
    write_json(output / "coupled-verification.json", report)
    print("Replayed both projects and verified component exchange, phase closure and all pressure steps.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "pack", "output", "test_log"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    validate(args.binary.resolve(), args.pack.resolve(), args.output.resolve(), args.test_log.resolve())
