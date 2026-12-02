#!/usr/bin/env python3
"""Replay the Whetstone Lake fixture through Mantlume and report field residuals."""

import argparse
import json
import math
from pathlib import Path
import subprocess


FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/whetstone-lake-egad071.json"
MOLAR_MASS = {
    "SiO2": 60.0843, "TiO2": 79.8658, "Al2O3": 101.9613, "Fe2O3": 159.687,
    "FeO": 71.844, "MnO": 70.9374, "MgO": 40.3044, "CaO": 56.0774, "Na2O": 61.9789,
    "K2O": 94.1960,
}
DRY_COMPONENTS = tuple(oxide for oxide in MOLAR_MASS if oxide != "Fe2O3")
PHASE_THRESHOLD = 0.10  # wt% of modeled wet bulk
WATER = 4.0  # g per 100 g of the dry, iron-adjusted modeled components


def percent(masses):
    total = sum(masses.values())
    return {component: 100.0 * mass / total for component, mass in masses.items()}


def dry_total_iron_basis(oxides):
    """Keep reported dry oxides and express their total iron as equivalent FeO."""
    weights = {key: oxides[key] for key in DRY_COMPONENTS if key in oxides}
    if "FeO_total" in oxides or "Fe2O3" in oxides:
        weights["FeO"] = (
            weights.get("FeO", 0.0) + oxides.get("FeO_total", 0.0)
            + 2 * MOLAR_MASS["FeO"] / MOLAR_MASS["Fe2O3"] * oxides.get("Fe2O3", 0.0)
        )
    return weights


def make_request(sample, specimen, assay, sources):
    bulk = specimen["model_bulks"][assay]
    reference = specimen["reference_pt"][assay]
    temperature = reference["temperature_c"]
    pressure = reference["pressure_gpa"]
    converted = percent({key: amount * MOLAR_MASS[key] for key, amount in bulk["oxide_mol_percent"].items()})
    location = {axis: specimen["location"][axis] for axis in ("latitude", "longitude")}
    scope = "text and Fig. 12c,d" if sample == "G2" else "estimated from Fig. 12e,f"
    return {
        "format": "mantlume-metapelite-path/1",
        "site": location,
        "bulk": {
            "id": f"Whetstone Lake {sample} / {specimen['field_id']} ({assay})",
            "source": f"Forshaw and Pattison (2023), Table 2, {sample} {assay} mol% dry oxides converted to wt%. {sources['doi']}",
            "oxides_wt_percent": converted,
        },
        "conditions": {
            "h2o_g_per_100g_dry": WATER,
            "fe3_fraction": bulk["modeled_fe3_fraction"],
            "source": "Table 2 modeled ferric fraction. Explicit 4 g H₂O per 100 g of modeled dry oxides tests the study's excess pure-H₂O assumption.",
        },
        "path": {
            "source": f"The reference point is {scope}. The nearby temperatures sample numerical sensitivity. Elapsed coordinates order the calculations.",
            "knots": [
                {"name": name, "elapsed_myr": elapsed, "pressure_gpa": pressure, "temperature_c": temperature + delta}
                for elapsed, (name, delta) in enumerate([
                    ("Cooler control", -1.0), ("Field comparison", 0.0), ("Warmer control", 1.0),
                ])
            ],
        },
        "steps_per_segment": 1,
    }


def chemistry(analyses, prediction, present):
    comparisons = []
    for analysis in analyses:
        comparison = {"observation": analysis, "basis": "shared dry oxides, total Fe as FeO"}
        if not present:
            comparisons.append(comparison)
            continue
        observed = percent(dry_total_iron_basis(analysis["oxide_wt_percent"]))
        model_masses = dry_total_iron_basis(prediction["component_mass_g_per_100g_bulk"])
        shared_masses = {oxide: model_masses[oxide] for oxide in observed}
        modeled = percent(shared_masses)
        comparison.update({
            "observed_normalized_wt_percent": observed,
            "modeled_normalized_wt_percent": modeled,
            "model_minus_observation_wt_percentage_points": {
                oxide: modeled[oxide] - amount for oxide, amount in observed.items()
            },
            "modeled_fraction_of_dry_mass_on_shared_basis": sum(shared_masses.values()) / sum(model_masses.values()),
        })
        comparisons.append(comparison)
    return comparisons


def compare(specimen, result):
    frame = next(frame for frame in result["frames"] if frame["waypoint"] == "Field comparison")
    modes = specimen["mode_vol_percent"]
    observed = set(modes) | set(specimen.get("peak_phase_without_counted_mode", []))
    prediction = {phase["code"]: phase for phase in frame["phases"]}
    solids = set(prediction) - {"H2O", "liq"}
    present = {code for code in solids if prediction[code]["wt_percent"] >= PHASE_THRESHOLD}
    volume_complete = bool(solids) and all(prediction[code]["solid_vol_percent"] is not None for code in solids)
    if volume_complete:
        volume_sum = sum(prediction[code]["solid_vol_percent"] for code in solids)
        if not math.isclose(volume_sum, 100.0, abs_tol=1e-8):
            raise ValueError(f"Solid volumes failed normalization ({volume_sum}%)")
    phases = {}
    for code in sorted(observed | solids):
        modeled = prediction.get(code)
        model_volume = (modeled["solid_vol_percent"] if modeled else 0.0) if volume_complete else None
        field_volume = modes.get(code, 0.0)
        phase = {
            "peak_observed": code in observed,
            "observed_mode_vol_percent": field_volume,
            "observed_mode_uncertainty_pp": specimen.get("mode_uncertainty_pp", {}).get(code),
            "predicted_above_threshold": code in present,
            "modeled_wt_percent_wet_bulk": modeled["wt_percent"] if modeled else 0.0,
            "modeled_solid_vol_percent": model_volume,
            "model_minus_observation_volume_percentage_points": model_volume - field_volume if volume_complete else None,
            "epma_comparisons": chemistry(specimen["epma"].get(code, []), modeled, code in present),
        }
        phases[code] = phase
    water = prediction.get("H2O", {}).get("wt_percent", 0.0)
    return {
        "status": frame["equilibrium"],
        "matched_phases": sorted(present & observed),
        "missing_peak_phases": sorted(observed - present),
        "extra_predicted_solids": sorted(present - observed),
        "mode_distance_vol_percentage_points": 0.5 * sum(abs(phase["model_minus_observation_volume_percentage_points"]) for phase in phases.values()) if volume_complete else None,
        "free_water_wt_percent_wet_bulk": water,
        "melt_wt_percent_wet_bulk": prediction.get("liq", {}).get("wt_percent", 0.0),
        "bulk_balance_residual_wt_percent": frame["max_bulk_balance_residual_wt_percent"],
        "largest_tested_tangent_deficit_kj_per_kg_phase": frame["largest_tested_tangent_deficit_kj_per_kg_phase"],
        "search_limit_frames": result["search_limit_frames"],
        "phases": phases,
    }


def replay(executable, output):
    fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))
    if fixture["format"] != "mantlume-whetstone-field-fixture/1":
        raise ValueError("Unsupported Whetstone Lake fixture format")
    output.mkdir(parents=True, exist_ok=True)
    report = {
        "format": "mantlume-whetstone-field-comparison/1",
        "sources": fixture["sources"],
        "phase_threshold_wt_percent_wet_bulk": PHASE_THRESHOLD,
        "specimens": {},
    }
    for sample, specimen in fixture["specimens"].items():
        cases = {}
        report["specimens"][sample] = {"observations": specimen, "cases": cases}
        for assay, reference in specimen["reference_pt"].items():
            label = f"{sample.lower()}-{assay.lower()}"
            request_path = output / f"{label}.json"
            result_path = output / f"{label}-result.json"
            request_path.write_text(json.dumps(make_request(sample, specimen, assay, fixture["sources"]), indent=2) + "\n", encoding="utf-8")
            run = subprocess.run([executable, "experiment", request_path, result_path], capture_output=True, text=True)
            case = {"conditions": reference, "request_file": request_path.name}
            cases[assay] = case
            if run.returncode:
                case.update({"status": "unavailable", "error": run.stderr.strip()})
            else:
                result = json.loads(result_path.read_text(encoding="utf-8"))
                case.update(compare(specimen, result))
                case["result_file"] = result_path.name
                report["model"] = result["model"]
                report["app_version"] = result["app_version"]
                report["volume_method"] = result["volume_method"]
            print(sample, assay, case["status"], case.get("missing_peak_phases"), case.get("extra_predicted_solids"))
    report_path = output / "whetstone-lake-comparison.json"
    report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n", encoding="utf-8")
    print(report_path)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mantlume", type=Path, help="Path to the locally built Mantlume executable")
    parser.add_argument("output", type=Path, help="Output directory for requests, model results and comparisons")
    args = parser.parse_args()
    replay(args.mantlume.resolve(strict=True), args.output.resolve())
