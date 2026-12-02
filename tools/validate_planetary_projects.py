#!/usr/bin/env python3
"""Replay the two saved projects and compare published and independent controls."""

import argparse
import json
import os
import subprocess
from decimal import Decimal as D
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
CONTROLS = (
    ("moon-apollo15-hadley", "lroc-apollo15-dtm", 0.03125, [
        (26.130484574322047, 3.5636705307451564, -1908.7930908203125),
        (26.1322, 3.6333, -1927.6751708984375), (25.75, 3.55, -10.714762687683105),
        (26.9, 3.56, None),
    ]),
    ("mars-gale-bradbury", "gale-bradbury-dtm", 0.005, [
        (-4.590435065, 137.445347685, -4508.0771484375),
        (-4.589466996, 137.441632997, -4500.970703125), (-4.592, 137.452, -4517.41259765625),
        (-4.61, 137.44, None),
    ]),
)


def validate(binary, pack_root, output):
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MANTLUME_ATLAS_PACKS=os.pathsep.join(str(pack_root / pack) for pack, *_ in CONTROLS))

    def run(*arguments):
        return subprocess.check_output([binary, *map(str, arguments)], env=env)

    def replay(name):
        saved = output / f"{name}.json"
        reopened = output / f"{name}-replayed.json"
        run("project", "save", ROOT / "examples" / f"{name}-project-setup.json", saved)
        run("project", "open", saved, reopened)
        assert saved.read_bytes() == reopened.read_bytes(), name
        return json.loads(saved.read_text())

    moon = replay("apollo-15555")
    mars = replay("gale-jake-m")
    assert moon["formation"]["feature_id"] == 173 and mars["formation"]["code"] == "HP"
    assays = json.loads(run("project", "assays"))
    assert {row["assay"]["sample_id"] for row in assays} == {"15555", "15556", "Jake_M-JM1", "Jake_M-JM2", "Jake_M-JM2n"}

    source_controls = []
    for pack, layer, tolerance, controls in CONTROLS:
        for lat, lon, source in controls:
            result = json.loads(run("atlas", "inspect", pack_root / pack, lat, lon))
            value = next(item["data"]["value"] for item in result["layers"] if item["id"] == layer)
            assert (value is None if source is None else abs(value - source) <= tolerance), (pack, value, source)
            source_controls.append({"pack": pack, "site": [lat, lon], "publisher_m": source, "pack_m": value})

    # Independent decimal calculation for Yb from the measured Apollo bulk and measured phase D values.
    yb, fraction = D("2.28"), D("0.10")
    coefficients = (D("0.168") * D("34.2") + D("0.070") * D("17.8")) / D("52")
    liquid = [yb / (coefficients + fraction * (1 - coefficients)),
              yb / fraction * (1 - (1 - fraction) ** (1 / coefficients))]
    lunar_cases = []
    for case, expected in zip(moon["simulation"]["cases"], liquid, strict=True):
        yb_result = next(e["melt_ppm"] for e in case["elements"] if e["element"] == "Yb")
        assert abs(yb_result - float(expected)) < 1e-10
        assert case["maximum_balance_residual_ppm_initial"] < 1e-12
        lunar_cases.append({"case": case["name"], "yb_expected_ppm": float(expected), "yb_replayed_ppm": yb_result})

    fixture = json.loads((ROOT / "tests/fixtures/mars-jake-m-stolper2013.json").read_text())
    request = output / "stolper2013-norm-input.json"
    request.write_text(json.dumps(fixture["request"]) + "\n")
    published = json.loads(run("experiment", request))
    norm_cases = []
    for frame, expected in zip(published["frames"], fixture["norms"], strict=True):
        values = dict(frame["norm_wt_percent"], plagioclase=frame["plagioclase_wt_percent"])
        differences = {key: values[key] - goal for key, goal in expected.items() if key in values}
        assert max(map(abs, differences.values())) < 0.35
        an_difference = frame["plagioclase_an_mol_percent"] - expected["plagioclase_an_mol_percent"]
        assert abs(an_difference) < 0.5
        norm_cases.append({"ferric_fraction": frame["ferric_iron_fraction"],
                           "phase_difference_wt_points": differences, "anorthite_difference_mol_points": an_difference})

    report = {"saved_projects_reopened_byte_for_byte": 2, "assay_count": len(assays),
              "terrain_controls": source_controls,
              "moon": {"benchmark": "Analytical modal redistribution using Apollo 15555 and Haupt CHV-E282 data",
                       "cases": lunar_cases},
              "mars": {"benchmark": fixture["source"], "cases": norm_cases}}
    (output / "planetary-verification.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Reopened two projects and matched all terrain, trace partition and normative phase controls.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("pack_root", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    validate(args.binary.resolve(), args.pack_root.resolve(), args.output.resolve())
