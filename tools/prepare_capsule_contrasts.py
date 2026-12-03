#!/usr/bin/env python3
"""Generate the capsule sensitivity fixture with the pinned direct MAGEMin sampler."""

import argparse
import hashlib
import json
from pathlib import Path

from prepare_metabasite_equilibria import prepare_weights, run_reference, starting_water_from_amphibole

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
REVISION = "129845602aa559731b6b0146e4581bd0e75a2642"


def case(sampler, name, filename):
    content = (FIXTURES / filename).read_bytes()
    source = json.loads(content)
    held_out = name == "16lzwx2"
    water = starting_water_from_amphibole(source) if held_out else 0.65
    bounds = (water - 0.4, water + 0.4) if held_out else (0.25, 1.05)
    points = [(row["pressure_gpa"], row["temperature_c"]) for row in source["runs"]]
    cases = [
        ("baseline", water, 0.10),
        ("lower-water", bounds[0], 0.10),
        ("higher-water", bounds[1], 0.10),
        ("lower-ferric-fraction", water, 0.05),
        ("higher-ferric-fraction", water, 0.20),
    ]
    output = []
    for scenario, h2o, ferric in cases:
        weights = prepare_weights(source["reported_bulk_wt_percent"], h2o, ferric)
        states = run_reference(sampler, weights, points)
        modes = []
        for row, (pressure, temperature), state in zip(source["runs"], points, states, strict=True):
            if held_out:
                totals = {key: sum(values[:11]) for key, values in state.items() if key != "H2O"}
            else:
                totals = {key: values[11] for key, values in state.items()}
            modes.append({
                "record_id": row["id"],
                "pressure_gpa": pressure,
                "temperature_c": temperature,
                "melt_percent": round(100.0 * totals.get("liq", 0.0) / sum(totals.values()), 7),
            })
        output.append({
            "id": scenario,
            "water_g_per_100g_dry": h2o,
            "ferric_fraction": ferric,
            "input_wt_basis": [float(f"{value:.15g}") for value in weights],
            "modes": modes,
        })
    return {
        "id": name,
        "observation_sha256": hashlib.sha256(content).hexdigest(),
        "melt_units": "wt% condensed bulk" if held_out else "vol% modeled bulk",
        "scenarios": output,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sampler", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    result = {
        "format": "palikoi-capsule-contrasts/1",
        "reference_engine": {
            "name": "MAGEMin 2.1.0, mb, Green et al. (2016), tc_ds62, augitic clinopyroxene and standard ilmenite",
            "code_revision": REVISION,
            "source": f"https://github.com/ComputationalThermodynamics/MAGEMin/tree/{REVISION}",
            "magemin_archive_sha256": "44758b113038f29345b980d16d125500db6327b1732618d9638c033d2619fadb",
            "nlopt_archive_sha256": "9d3bcd81ca220a8761a21074d8073012720394f20b26499da1b5718af59c6976",
            "sampler_source_sha256": hashlib.sha256(
                (FIXTURES.parents[1] / "tools" / "sample_metabasite_equilibria.c").read_bytes()
            ).hexdigest(),
        },
        "oxide_order": ["SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "H2O"],
        "cases": [
            case(args.sampler, "acebuches", "acebuches-lopez-castro.json"),
            case(args.sampler, "16lzwx2", "16lzwx2-wang.json"),
        ],
    }
    args.output.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
