#!/usr/bin/env python3
"""Replay Kinnairdy and vary water, oxidation, residence time and fluid escape."""

import argparse
import copy
import json
import math
import os
from pathlib import Path
import subprocess

from validate_coupled_transect import ROOT, check_history, write_json
from validate_project_replay import check_tables, read_json


OBSERVED = {"and": "andalusite", "bi": "biotite", "g": "garnet", "mu": "muscovite",
            "sill": "sillimanite", "st": "staurolite"}
ASSEMBLAGE_THRESHOLD_WT_PERCENT = 0.10


def summary(document):
    simulation = document["simulation"]
    report = check_history(simulation)
    peak = max(simulation["frames"], key=lambda frame: frame["temperature_c"])
    phases = {phase["code"]: phase for phase in peak["phases"]}
    predicted = {code for code, phase in phases.items() if phase["wt_percent"] >= ASSEMBLAGE_THRESHOLD_WT_PERCENT}
    report.update({
        "peak_age_ma": peak["age_ma"],
        "peak_modes_in_modeled_parcel_wt_percent": {code: phase["wt_percent"] for code, phase in phases.items()},
        "reported_phases_recovered_at_model_peak": sorted(OBSERVED.keys() & predicted),
        "reported_phases_missing_at_model_peak": sorted(OBSERVED.keys() - predicted),
    })
    return report


def validate(binary, buchan, britain, output):
    env = dict(os.environ, PALIKOI_ATLAS_PACKS=os.pathsep.join(map(str, (buchan, britain))))

    def run(*args):
        return subprocess.check_output([binary, "project", *args], env=env, text=True)

    request = ROOT / "examples/buchan-kinnairdy-coupled-setup.json"
    reference_path = output / "buchan-kinnairdy-project.json"
    run("save", request, reference_path)
    replay = output / "buchan-kinnairdy-replay.json"
    run("open", reference_path, replay)
    assert reference_path.read_bytes() == replay.read_bytes()
    replay.unlink()
    reference = read_json(reference_path)
    assert reference["format"] == "mantlume-project/2" and len(reference["pack_pins"]) == 2
    assay = reference["assay"]["record"]["attributes"]
    original = assay["original"]
    assert original["grid_reference"] == "NJ611498" and original["location_source_row"] == 54
    flags = json.loads(original["assemblage_source_flags"])
    assert {key for key, value in flags.items() if value == "x"} == {"And", "Bt", "Grt", "Ms", "Sil", "St"}
    assert reference["formation"]["code"] == "SOHI"
    ferrous = original["measured_feo_wt_percent"]
    total = assay["assay"]["measurements"]["values"]["Fe2O3_total"]
    ferric = 1 - (ferrous / 71.844) / (2 * total / 159.687)
    setup = read_json(request)
    assert math.isclose(ferric, setup["experiment"]["conditions"]["fe3_fraction"], abs_tol=1e-12)
    nominal = summary(reference)
    assert 0.35 <= nominal["pressure_at_peak_temperature_gpa"] <= 0.40
    assert abs(nominal["peak_age_ma"] - 467.2) <= 2.1
    assert nominal["largest_melt_wt_percent_before_extraction"] == 0.0
    tables = check_tables(run, reference_path, output, reference)

    def variant(name, edits):
        inputs = copy.deepcopy(setup)
        for group, key, value in edits:
            field = inputs["experiment"][group]
            if key == "residence_end":
                field["knots"][2]["elapsed_myr"] = value
            else:
                field[key] = value
        changed = write_json(output / f"{name}-setup.json", inputs)
        target = output / f"{name}-project.json"
        run("save", changed, target)
        measurements = summary(read_json(target))
        changed.unlink()
        target.unlink()
        return {"parameters": edits, "results": measurements}

    variants = dict(
        less_water=variant("less-water", [("conditions", "h2o_g_per_100g_dry", 0.75)]),
        more_water=variant("more-water", [("conditions", "h2o_g_per_100g_dry", 4.0)]),
        lower_oxidation=variant("lower-oxidation", [("conditions", "fe3_fraction", ferric - 0.05)]),
        higher_oxidation=variant("higher-oxidation", [("conditions", "fe3_fraction", ferric + 0.05)]),
        earlier_exhumation=variant("earlier-exhumation", [("burial_history", "residence_end", 5.9)]),
        later_exhumation=variant("later-exhumation", [("burial_history", "residence_end", 10.1)]),
        water_rich=variant("water-rich", [("conditions", "h2o_g_per_100g_dry", 6.0)]),
        wetter_closed=variant("wetter-closed", [("conditions", "h2o_g_per_100g_dry", 6.0),
                                                   ("extraction", "fluid_rate_per_myr", 0.0)]),
        wetter_fast=variant("wetter-fast", [("conditions", "h2o_g_per_100g_dry", 6.0),
                                               ("extraction", "fluid_rate_per_myr", 0.09)]),
    )
    assert variants["wetter_closed"]["results"]["extracted_fluid_g_per_initial_kg"] == 0.0
    assert 0.0 < variants["water_rich"]["results"]["extracted_fluid_g_per_initial_kg"] < variants["wetter_fast"]["results"]["extracted_fluid_g_per_initial_kg"]
    source = {
        "phase_observations": {
            "sample": "43945", "table": "S1 row 54",
            "doi": "10.6084/m9.figshare.16515396.v1", "phases": OBSERVED,
        },
        "published_regional_interpretations": {
            "pressure_gpa": [0.35, 0.40], "approximate_temperature_c": 550,
            "pressure_temperature_doi": "10.1144/jgs2021-040, Fig. 16c",
            "monazite_age_ma": 467.2, "reported_monazite_uncertainty_ma": 2.1,
            "monazite_doi": "10.1144/jgs2021-040, Fig. S5h",
            "approximate_regional_cooling_ma": 460, "regional_cooling_doi": "10.1144/gsjgs.152.2.0383",
        },
    }
    report = {"format": "mantlume-buchan-verification/1", "app_version": reference["simulation"]["app_version"],
              "source": source, "project_format": reference["format"], "pinned_inputs": reference["pack_pins"],
              "mode_threshold_wt_percent": ASSEMBLAGE_THRESHOLD_WT_PERCENT,
              "tables": tables, "nominal": nominal, "sensitivity": variants}
    write_json(output / "buchan-kinnairdy-verification.json", report)
    print(json.dumps(nominal, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("buchan_atlas", type=Path)
    parser.add_argument("britain_atlas", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    validate(args.binary.resolve(), args.buchan_atlas.resolve(), args.britain_atlas.resolve(), args.output)
