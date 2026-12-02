#!/usr/bin/env python3
"""Build pinned closed-system grids with the preparation-only sampler."""

import argparse
import hashlib
import json
import math
import struct
import subprocess
from pathlib import Path

from local_reference import required_reference


ROOT = Path(__file__).resolve().parents[1]
COMPONENTS = ("SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O")
PRESSURE = (0.55, 0.01, 11)
TEMPERATURE = (780.0, 5.0, 35)
WATER_G_PER_100G = 0.65
FERRIC_FRACTION = 0.10


def prepare_weights(assay, water=WATER_G_PER_100G, ferric=FERRIC_FRACTION):
    iron = 2 * assay["Fe2O3_total"] / 159.687
    oxides = [assay[name] for name in COMPONENTS[:4]]
    oxides += [iron * 71.844, assay["K2O"], assay["Na2O"], assay["TiO2"], iron * 15.999 * ferric / 2]
    return oxides + [water / 100 * sum(oxides)]


def run_reference(sampler, weights, points):
    lines = "".join(" ".join(map(str, [round(p * 10, 10), t, *weights])) + "\n" for p, t in points)
    output = subprocess.check_output([sampler], input=lines, text=True)
    states = []
    for cell in output.strip().split("\nend"):
        lines = cell.splitlines()
        lines = [line for line in lines if line.strip()]
        if not lines:
            continue
        word, p, t, *bulk = lines[0].split()
        if word != "state":
            raise ValueError("Unexpected reference output: " + lines[0])
        pressure, temperature = points[len(states)]
        if not (math.isclose(float(p) / 10, pressure) and math.isclose(float(t), temperature)):
            raise ValueError(f"Unexpected reference coordinates: {p} kbar and {t} C")
        inventories = {}
        for line in lines[1:]:
            word, code, mode, density, *comp = line.split()
            mode, density = float(mode), float(density)
            if word != "phase" or mode <= 0 or not math.isfinite(density) or density <= 0:
                raise ValueError(f"Invalid phase at {p} kbar and {t} C: {line}")
            if len(comp) != 10:
                raise ValueError("Unexpected reference composition basis")
            masses = [mode * float(value) for value in comp]
            masses.insert(9, 0.0)
            parts = inventories.setdefault(code, [0.0] * 12)
            for k, mass in enumerate(masses):
                parts[k] += mass
            parts[11] += mode * 1e6 / density
        restored = [sum(values[i] for values in inventories.values()) for i in range(11)]
        supplied = [float(value) for value in bulk]
        supplied.insert(9, 0.0)
        normalizer = sum(weights)
        normalized_input = [value / normalizer for value in weights]
        normalized_input.insert(9, 0.0)
        error = max(abs(a - b) for a, b in zip(restored, normalized_input, strict=True))
        if not inventories or not math.isfinite(error) or error > 1.9e-6 or max(abs(a-b) for a,b in zip(supplied, normalized_input, strict=True)) > 1.9e-6:
            raise ValueError(f"Reference mass check failed at {p} kbar and {t} C: {error}")
        states.append(inventories)
    if len(states) != len(points):
        raise ValueError("Incomplete reference grid")
    return states


def starting_water_from_amphibole(field):
    """Dry oxide masses, 23 anhydrous oxygen atoms and one structural H2O."""
    control = field["runs"][0]
    amphibole = next(row for row in control["compositions"] if row["phase"] == "amp")
    mass = dict(zip(field["probe_oxide_columns"], amphibole["mean"], strict=True))
    oxides = {
        "SiO2": (60.0843, 2), "TiO2": (79.866, 2), "Al2O3": (101.9613, 3), "FeO": (71.844, 1),
        "MnO": (70.937, 1), "MgO": (40.3044, 1), "CaO": (56.0774, 1),
        "Na2O": (61.9789, 1), "K2O": (94.196, 1),
    }
    dry_mass = sum(mass[code] for code in oxides)
    anhydrous_oxygen = sum(mass[code] * oxygen / mw for code, (mw, oxygen) in oxides.items())
    structural_water = anhydrous_oxygen / 23 * 18.01528
    water_wt_percent = control["modes"]["amp"][0] * structural_water / (dry_mass + structural_water)
    return 100 * water_wt_percent / (100 - water_wt_percent)


def prepare(sampler, table, metadata, controls, series):
    independent = series == "16lzwx2"
    fixture = required_reference("16lzwx2-wang.json") if independent else ROOT / "tests/fixtures/acebuches-lopez-castro.json"
    field = json.loads(fixture.read_text())
    assay = field["reported_bulk_wt_percent"]
    water = starting_water_from_amphibole(field) if independent else WATER_G_PER_100G
    weights = prepare_weights(assay, water)
    p0, dp, np = (1.5, 0.01, 1) if independent else PRESSURE
    t0, dt, nt = (800.0, 5.0, 41) if independent else TEMPERATURE
    nodes = [(p0 + ip * dp, t0 + it * dt) for it in range(nt) for ip in range(np)]
    states = run_reference(sampler, weights, nodes)
    codes = sorted({code for state in states for code in state})
    header = b"MTLPT002\n" + bytes((len(codes),))
    for code in codes:
        header += bytes((len(code),)) + code.encode("ascii")
    offsets, payload = [0], bytearray()
    for state in states:
        for code, parts in sorted(state.items()):
            payload.extend(struct.pack("<B12f", codes.index(code), *parts))
        offsets.append(len(payload))
    table.write_bytes(header + struct.pack(f"<{len(offsets)}I", *offsets) + payload)
    excluded = {"MnO": assay["MnO"]}
    if independent:
        excluded["P2O5"] = assay["P2O5"]
    modeled = dict(assay, MnO=0.0)
    modeled.pop("P2O5", None)
    note = (
        "Structural water from R159 amphibole with two OH sites and reported 60 wt% amphibole. "
        "The bulk ferric fraction is an assumed input. No melt-run measurements set these inputs."
        if independent else
        "Bound-water scenario guided by SL-1 melt amount. Starting bulk water and Fe3+/total Fe were unreported."
    )
    manifest = {
        "format": "mantlume-fixed-bulk-equilibrium-grid/2",
        "id": "eastern-himalaya-16lzwx2" if independent else "acebuches-amphibolite",
        "material": field["material"], "assay": {"source": field["source"], "reported_wt_percent": assay,
                  "wt_percent": modeled, "excluded_wt_percent": excluded},
        "assumptions": {
            "ferric_fraction_of_total_iron": FERRIC_FRACTION,
            "water_g_added_to_reported_dry_oxide_basis": weights[-1],
            "water_g_per_100g_dry_modeled": water,
            "notes": note,
        },
        "engine": {"name": "MAGEMin", "version": "2.1.0", "revision": "129845602aa559731b6b0146e4581bd0e75a2642",
                   "database": "mb (tc_ds62)", "solution_models": "https://doi.org/10.1111/jmg.12211",
                   "model_choices": "Augitic clinopyroxene and standard ilmenite", "components": COMPONENTS},
        "grid": {"pressure_gpa": {"start": p0, "step": dp, "count": np},
                 "temperature_c": {"start": t0, "step": dt, "count": nt}},
        "volume_method": "Phase mass divided by its MAGEMin density in kg/m3, converted to cm3 per kg modeled bulk.",
        "table_sha256": hashlib.sha256(table.read_bytes()).hexdigest(),
    }
    if independent:
        manifest["interpretation"] = (
            "Held-out experimental comparison at 1.50 GPa, above the 1.30 GPa calibration range "
            "of the Green et al. activity–composition models. The table supports one pressure."
        )
    metadata.write_text(json.dumps(manifest, indent=2) + "\n")
    if controls is not None:
        pressures = [p0] if np == 1 else [p0 + (ip + .5) * dp for ip in range(np - 1)]
        samples = [(p, t0 + (it + .5) * dt) for it in range(nt - 1) for p in pressures]
        support = run_reference(sampler, weights, samples)
        controls.write_text(json.dumps([{"pressure_gpa": p, "temperature_c": t, "phases": data}
                                       for (p,t), data in zip(samples, support, strict=True)]) + "\n")
    print(f"{len(nodes)} accepted equilibria with {len(codes)} phase codes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sampler", type=Path)
    parser.add_argument("table", type=Path)
    parser.add_argument("metadata", type=Path)
    parser.add_argument("--controls", type=Path)
    parser.add_argument("--series", choices=("acebuches", "16lzwx2"), default="acebuches")
    args = parser.parse_args()
    prepare(args.sampler, args.table, args.metadata, args.controls, args.series)
