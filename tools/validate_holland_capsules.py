"""Compare the corrected Holland model with the held-out saturated Lascar runs."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess

FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/lascar-saturated-stechern-2024.json"
CALIBRATION = "holland-2018-ds634-hb-corrected"
CALIBRATION_SHA256 = "36c59304f10ee0dcd0f28f85e742b7effd2416aa1a925848a8a86ee647722fdd"
FERRIC_FRACTIONS = (0.15, 0.30, 0.45)
WATER_G_PER_100G_DRY = 10.0


def comparison_bulk(reported, ferric_fraction):
    oxides = {oxide: weight for oxide, weight in reported.items() if oxide not in ("MnO", "P2O5")}
    oxides["O"] = oxides["FeO"] * ferric_fraction * 15.999 / (2.0 * 71.844)
    oxides["H2O"] = WATER_G_PER_100G_DRY / 100.0 * sum(oxides.values())
    total = sum(oxides.values())
    return {oxide: 100.0 * weight / total for oxide, weight in oxides.items()}


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, allow_nan=False) + "\n", encoding="utf-8")


def validate(binary, output):
    raw = FIXTURE.read_bytes()
    study = json.loads(raw)
    output.mkdir(parents=True, exist_ok=False)
    comparisons = []
    for fraction in FERRIC_FRACTIONS:
        request = {
            "format": "palikoi-igneous-gibbs/1",
            "source": f"{study['source']}. Assumed ferric fraction {fraction}; added water for saturation.",
            "calibration": CALIBRATION,
            "calibration_sha256": CALIBRATION_SHA256,
            "bulk_wt_percent": comparison_bulk(study["reported_dry_oxide_wt_percent"], fraction),
            "waypoints": [{"pressure_gpa": study["pressure_gpa"], "temperature_c": run["temperature_c"]}
                          for run in study["cases"]],
        }
        stem = f"lascar-fe3-{fraction:.2f}"
        path = output / f"{stem}-request.json"
        write_json(path, request)
        result = json.loads(subprocess.check_output([binary, "experiment", path], text=True))
        write_json(output / f"{stem}-result.json", result)
        for run, frame in zip(study["cases"], result["result"]["frames"], strict=True):
            phases = {phase["phase"]: phase for phase in frame["assemblage"]}
            melt = phases.get("liq")
            fluid = sum(phases.pop(code, {}).get("fraction_in_equilibrium", 0.0) for code in ("fl", "H2O"))
            modes = {code: 100.0 * phase["fraction_in_equilibrium"] / (1.0 - fluid)
                     for code, phase in phases.items()}
            glass_water = (100.0 * melt["components_kg_per_initial_kg"]["H2O"]
                           / melt["fraction_in_equilibrium"]) if melt else None
            comparisons.append({
                "capsule": run,
                "assumed_ferric_fraction": fraction,
                "modeled_free_fluid_wt_percent": 100.0 * fluid,
                "modeled_glass_h2o_wt_percent": glass_water,
                "modeled_fluid_free_wt_percent": modes,
                "melt_residual_weight_percentage_points": modes.get("liq", 0.0)
                - run["observed_modes_wt_percent"]["liq"],
                "maximum_oxide_residual_fraction": frame["maximum_oxide_residual_fraction"],
                "reached_search_limit": frame["reached_search_limit"],
            })
    write_json(output / "comparison.json", {
        "source": study["source"],
        "fixture_sha256": hashlib.sha256(raw).hexdigest(),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "water_g_per_100g_modeled_dry_bulk": WATER_G_PER_100G_DRY,
        "redox_assumption": "Fixed bulk excess oxygen at the listed ferric fractions. The capsules report buffered fugacity.",
        "comparisons": comparisons,
    })


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("new_output_directory", type=Path)
    args = parser.parse_args()
    validate(args.binary.resolve(strict=True), args.new_output_directory)
