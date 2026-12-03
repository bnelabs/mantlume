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
MAX_GRID_NODES = 4096
MAX_LOCAL_TABLE_BYTES = 2 * 1024 * 1024
LOCAL_AXES_MAGIC = b"PLKMB003\n"
WATER_G_PER_100G = 0.65
FERRIC_FRACTION = 0.10
DRY_ASSAY_COMPONENTS = ("SiO2", "Al2O3", "CaO", "MgO", "Fe2O3_total", "K2O", "Na2O", "TiO2")


def prepare_weights(assay, water=WATER_G_PER_100G, ferric=FERRIC_FRACTION):
    iron = 2 * assay["Fe2O3_total"] / 159.687
    oxides = [assay[name] for name in COMPONENTS[:4]]
    oxides += [iron * 71.844, assay["K2O"], assay["Na2O"], assay["TiO2"], iron * 15.999 * ferric / 2]
    return oxides + [water / 100 * sum(oxides)]


def pressure_kbar(pressure_gpa):
    return round(pressure_gpa * 10, 10)


def run_reference(sampler, weights, points):
    lines = "".join(" ".join(map(str, [pressure_kbar(p), t, *weights])) + "\n" for p, t in points)
    output = subprocess.check_output([sampler.resolve()], input=lines, text=True)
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
            if word != "phase" or not math.isfinite(mode) or mode <= 0 or not math.isfinite(density) or density <= 0:
                raise ValueError(f"Invalid phase at {p} kbar and {t} C: {line}")
            if len(comp) != 10:
                raise ValueError("Unexpected reference composition basis")
            masses = [mode * float(value) for value in comp]
            if not all(map(math.isfinite, masses)):
                raise ValueError(f"Nonfinite component mass at {p} kbar and {t} C: {line}")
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
        if not inventories or not all(map(math.isfinite, [*supplied, *restored])) or error > 1.9e-6 or max(abs(a-b) for a,b in zip(supplied, normalized_input, strict=True)) > 1.9e-6:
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


def encode_table(states):
    codes = sorted({code for state in states for code in state})
    header = b"MTLPT002\n" + bytes((len(codes),))
    for code in codes:
        header += bytes((len(code),)) + code.encode("ascii")
    offsets, payload = [0], bytearray()
    for state in states:
        for code, parts in sorted(state.items()):
            payload.extend(struct.pack("<B12f", codes.index(code), *parts))
        offsets.append(len(payload))
    return header + struct.pack(f"<{len(offsets)}I", *offsets) + payload, len(codes)


def reference_engine():
    return {"name": "MAGEMin", "version": "2.1.0", "revision": "129845602aa559731b6b0146e4581bd0e75a2642",
            "database": "mb (tc_ds62)", "solution_models": "https://doi.org/10.1111/jmg.12211",
            "model_choices": "Augitic clinopyroxene and standard ilmenite", "components": COMPONENTS}


def grid_axes(pressure, temperature):
    p0, dp, np = pressure
    t0, dt, nt = temperature
    return {"pressure_gpa": {"start": p0, "step": dp, "count": np},
            "temperature_c": {"start": t0, "step": dt, "count": nt}}


def grid_nodes(pressure, temperature):
    p0, dp, np = pressure
    t0, dt, nt = temperature
    return [(p0 + ip * dp, t0 + it * dt) for it in range(nt) for ip in range(np)]


def write_controls(sampler, weights, pressure, temperature, path):
    p0, dp, np = pressure
    t0, dt, nt = temperature
    pressures = [p0] if np == 1 else [p0 + (ip + .5) * dp for ip in range(np - 1)]
    temperatures = [t0] if nt == 1 else [t0 + (it + .5) * dt for it in range(nt - 1)]
    samples = [(p, t) for t in temperatures for p in pressures]
    support = run_reference(sampler, weights, samples)
    path.write_text(json.dumps([{"pressure_gpa": p, "temperature_c": t, "phases": data}
                               for (p,t), data in zip(samples, support, strict=True)]) + "\n")


def prepare(sampler, table, metadata, controls, series):
    independent = series == "16lzwx2"
    fixture = required_reference("16lzwx2-wang.json") if independent else ROOT / "tests/fixtures/acebuches-lopez-castro.json"
    field = json.loads(fixture.read_text())
    assay = field["reported_bulk_wt_percent"]
    assay_source = field["source"]
    if independent:
        # Keep the published grid metadata independent of the observation fixture edition.
        assay_source = {key: assay_source[key] for key in ("citation", "doi", "url")}
    water = starting_water_from_amphibole(field) if independent else WATER_G_PER_100G
    weights = prepare_weights(assay, water)
    pressure = (1.5, 0.01, 1) if independent else PRESSURE
    temperature = (800.0, 5.0, 41) if independent else TEMPERATURE
    nodes = grid_nodes(pressure, temperature)
    payload, code_count = encode_table(run_reference(sampler, weights, nodes))
    table.write_bytes(payload)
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
        "material": field["material"], "assay": {"source": assay_source, "reported_wt_percent": assay,
                  "wt_percent": modeled, "excluded_wt_percent": excluded},
        "assumptions": {
            "ferric_fraction_of_total_iron": FERRIC_FRACTION,
            "water_g_added_to_reported_dry_oxide_basis": weights[-1],
            "water_g_per_100g_dry_modeled": water,
            "notes": note,
        },
        "engine": reference_engine(),
        "grid": grid_axes(pressure, temperature),
        "volume_method": "Phase mass divided by its MAGEMin density in kg/m3, converted to cm3 per kg modeled bulk.",
        "table_sha256": hashlib.sha256(payload).hexdigest(),
    }
    if independent:
        manifest["interpretation"] = (
            "Held-out experimental comparison at 1.50 GPa, above the 1.30 GPa calibration range "
            "of the Green et al. activity–composition models. The table supports one pressure."
        )
    metadata.write_text(json.dumps(manifest, indent=2) + "\n")
    if controls is not None:
        write_controls(sampler, weights, pressure, temperature, controls)
    print(f"{len(nodes)} accepted equilibria with {code_count} phase codes")


def text_field(data, key):
    value = data.get(key)
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"Provide a nonempty {key}.")
    return value


def bounded(value, key, upper):
    if type(value) not in (float, int) or not 0 <= value <= upper:
        raise ValueError(f"{key} must be a finite number in 0–{upper}.")
    return value


def custom_axes(grid):
    def axis(key, minimum):
        values = grid[key]
        start, step, count = (values[k] for k in ("start", "step", "count"))
        if (type(start) not in (float, int) or not math.isfinite(start) or start <= minimum
                or type(step) not in (float, int) or not math.isfinite(step) or step <= 0
                or type(count) is not int or not 1 <= count <= 1024):
            raise ValueError(f"Invalid {key} axis. Use start > {minimum}, positive step and 1–1024 nodes.")
        if (not math.isfinite(start + (count - 1) * step)
                or any(start + i * step <= start + (i - 1) * step for i in range(1, count))):
            raise ValueError(f"The {key} axis must have finite, distinct coordinates.")
        return start, step, count

    pressure = axis("pressure_gpa", 0)
    temperature = axis("temperature_c", -273.15)
    if pressure[2] * temperature[2] > MAX_GRID_NODES:
        raise ValueError(f"Use at most {MAX_GRID_NODES} local equilibrium nodes.")
    p0, step, count = pressure
    sampler_nodes = [pressure_kbar(p0 + i * step) for i in range(count)]
    if sampler_nodes[0] <= 0 or not math.isfinite(sampler_nodes[-1]) or len(set(sampler_nodes)) != count:
        raise ValueError("Choose distinct positive pressure nodes at the sampler's kbar precision.")
    return pressure, temperature


def prepare_custom(sampler, table, metadata, controls, assay_path, template, experiment):
    outputs = [path.resolve() for path in (table, metadata, controls, experiment) if path is not None]
    if len(outputs) != len(set(outputs)) or set(outputs) & {assay_path.resolve(), template.resolve(), sampler.resolve()}:
        raise ValueError("Choose distinct outputs apart from the assay, sampler and template.")
    assay = json.loads(assay_path.read_text())
    assay_id = text_field(assay, "id")
    if assay_id in ("acebuches-amphibolite", "eastern-himalaya-16lzwx2"):
        raise ValueError("Choose a custom assay ID distinct from the two published controls.")
    material, source = text_field(assay, "material"), text_field(assay, "source")
    composition = assay["reported_bulk_wt_percent"]
    for name in DRY_ASSAY_COMPONENTS:
        bounded(composition.get(name), name, 100)
    for name, value in composition.items():
        bounded(value, name, 100)
    if any(key in composition for key in ("FeO", "Fe2O3", "FeO_total", "O", "H2O")):
        raise ValueError("Report iron as Fe2O3_total and supply water and ferric fraction in conditions.")
    modeled = {name: composition[name] for name in DRY_ASSAY_COMPONENTS} | {"MnO": 0.0}
    if sum(modeled.values()) <= 0:
        raise ValueError("Provide a positive modeled dry oxide total.")
    excluded = {name: value for name, value in composition.items() if name not in DRY_ASSAY_COMPONENTS}
    conditions = assay["conditions"]
    water = bounded(conditions.get("h2o_g_per_100g_dry"), "h2o_g_per_100g_dry", 25)
    ferric = bounded(conditions.get("fe3_fraction"), "fe3_fraction", 1)
    assumptions_source = text_field(conditions, "source")
    request = json.loads(template.read_text())
    if request.get("format") != "mantlume-metabasite-path/1" or "local_equilibrium_grid" in request:
        raise ValueError("Supply a metabasite path template without a local grid.")
    weights = prepare_weights(modeled, water, ferric)
    pressure, temperature = custom_axes(assay.get("grid", grid_axes(PRESSURE, TEMPERATURE)))
    nodes = grid_nodes(pressure, temperature)
    payload, code_count = encode_table(run_reference(sampler, weights, nodes))
    edition = 2
    if "grid" in assay:
        payload = LOCAL_AXES_MAGIC + struct.pack("<ddIddI", *pressure, *temperature) + payload
        edition = 3
    if len(payload) > MAX_LOCAL_TABLE_BYTES:
        raise ValueError("The prepared table exceeds 2 MiB. Choose fewer local equilibrium nodes.")
    manifest = {
        "format": f"palikoi-fixed-bulk-equilibrium-grid/{edition}",
        "id": assay_id,
        "material": material,
        "assay": {"source": source, "reported_wt_percent": composition,
                  "wt_percent": modeled, "excluded_wt_percent": excluded},
        "assumptions": {"ferric_fraction_of_total_iron": ferric,
                        "water_g_added_to_reported_dry_oxide_basis": weights[-1],
                        "water_g_per_100g_dry_modeled": water, "source": assumptions_source},
        "engine": reference_engine(),
        "grid": grid_axes(pressure, temperature),
        "volume_method": "Phase mass divided by its MAGEMin density in kg/m3, converted to cm3 per kg modeled bulk.",
        "table_sha256": hashlib.sha256(payload).hexdigest(),
        "interpretation": "Locally prepared closed-system numerical equilibrium. Compare with independent observations for the selected assay.",
    }
    request["bulk_reference"] = assay_id
    request["local_equilibrium_grid"] = {"manifest": manifest, "table_hex": payload.hex()}
    table.write_bytes(payload)
    metadata.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    experiment.write_text(json.dumps(request, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if controls is not None:
        write_controls(sampler, weights, pressure, temperature, controls)
    print(f"{len(nodes)} accepted local equilibria with {code_count} phase codes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sampler", type=Path)
    parser.add_argument("table", type=Path)
    parser.add_argument("metadata", type=Path)
    parser.add_argument("--controls", type=Path)
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument("--series", choices=("acebuches", "16lzwx2"))
    choice.add_argument("--assay", type=Path, help="User-supplied assay with explicit water, oxidation and optional P–T axes")
    parser.add_argument("--path-template", type=Path, help="Metabasite path template for a custom assay")
    parser.add_argument("--experiment-output", type=Path, help="Write an offline custom experiment request")
    args = parser.parse_args()
    if args.assay:
        if args.path_template is None or args.experiment_output is None:
            parser.error("--assay requires --path-template and --experiment-output")
        try:
            prepare_custom(args.sampler, args.table, args.metadata, args.controls, args.assay,
                           args.path_template, args.experiment_output)
        except (AttributeError, KeyError, OverflowError, TypeError, ValueError, OSError, subprocess.CalledProcessError) as error:
            parser.error(str(error))
    else:
        if args.path_template or args.experiment_output:
            parser.error("--path-template and --experiment-output require --assay")
        prepare(args.sampler, args.table, args.metadata, args.controls, args.series or "acebuches")
