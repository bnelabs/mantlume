#!/usr/bin/env python3
"""Build the Acebuches closed-system grid with the preparation-only sampler."""

import argparse
import hashlib
import json
import math
import struct
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
COMPONENTS = ("SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O")
PRESSURE = (0.55, 0.01, 11)
TEMPERATURE = (780.0, 5.0, 35)
WATER_G_PER_100G = 0.65
FERRIC_FRACTION = 0.10


def prepare_weights(assay):
    iron = 2 * assay["Fe2O3_total"] / 159.687
    oxides = [assay[name] for name in COMPONENTS[:4]]
    oxides += [iron * 71.844, assay["K2O"], assay["Na2O"], assay["TiO2"], iron * 15.999 * FERRIC_FRACTION / 2]
    return oxides + [WATER_G_PER_100G / 100 * sum(oxides)]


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


def prepare(sampler, table, metadata, controls):
    field = json.loads((ROOT / "tests/fixtures/acebuches-lopez-castro.json").read_text())
    assay = field["reported_bulk_wt_percent"]
    weights = prepare_weights(assay)
    p0, dp, np = PRESSURE
    t0, dt, nt = TEMPERATURE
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
    manifest = {
        "format": "mantlume-fixed-bulk-equilibrium-grid/2", "id": "acebuches-amphibolite",
        "material": field["material"], "assay": {"source": field["source"], "reported_wt_percent": assay,
                  "wt_percent": dict(assay, MnO=0.0), "excluded_wt_percent": {"MnO": assay["MnO"]}},
        "assumptions": {
            "ferric_fraction_of_total_iron": FERRIC_FRACTION,
            "water_g_added_to_reported_dry_oxide_basis": weights[-1],
            "water_g_per_100g_dry_modeled": WATER_G_PER_100G,
            "notes": "Bound-water scenario guided by SL-1 melt amount. Starting bulk water and Fe3+/total Fe were unreported.",
        },
        "engine": {"name": "MAGEMin", "version": "2.1.0", "revision": "129845602aa559731b6b0146e4581bd0e75a2642",
                   "database": "mb (tc_ds62)", "solution_models": "https://doi.org/10.1111/jmg.12211",
                   "model_choices": "Augitic clinopyroxene and standard ilmenite", "components": COMPONENTS},
        "grid": {"pressure_gpa": {"start": p0, "step": dp, "count": np},
                 "temperature_c": {"start": t0, "step": dt, "count": nt}},
        "volume_method": "Phase mass divided by its MAGEMin density in kg/m3, converted to cm3 per kg modeled bulk.",
        "table_sha256": hashlib.sha256(table.read_bytes()).hexdigest(),
    }
    metadata.write_text(json.dumps(manifest, indent=2) + "\n")
    if controls is not None:
        samples = [(p0 + (ip + .5) * dp, t0 + (it + .5) * dt)
                   for it in range(nt - 1) for ip in range(np - 1)]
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
    args = parser.parse_args()
    prepare(args.sampler, args.table, args.metadata, args.controls)
