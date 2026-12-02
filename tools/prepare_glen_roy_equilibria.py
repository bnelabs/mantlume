#!/usr/bin/env python3
"""Build the fixed-bulk Glen Roy equilibrium grid with the pinned reference solver."""

import argparse
from concurrent.futures import ProcessPoolExecutor
from contextlib import ExitStack
from itertools import accumulate
import json
import math
from pathlib import Path

from local_reference import required_reference
import struct

from magemin import MAGEMin


MAGIC = b"MTLPT001\n"
OXIDE_MASS = {"Fe2O3_total": 159.687, "FeO": 71.844, "O": 15.999}
REFERENCE_BALANCE_LIMIT = 1e-6
ROOT = Path(__file__).resolve().parent.parent


def bulk_inputs(manifest):
    measured = manifest["assay"]["wt_percent"]
    assumptions = manifest["assumptions"]
    bulk = {code: measured[code] for code in manifest["engine"]["components"] if code in measured}
    iron = 2 * measured["Fe2O3_total"] / OXIDE_MASS["Fe2O3_total"]
    bulk["FeO"] = OXIDE_MASS["FeO"] * iron
    bulk["O"] = OXIDE_MASS["O"] * iron * assumptions["ferric_fraction_of_total_iron"] / 2
    bulk["H2O"] = assumptions["water_g_added_to_reported_dry_oxide_basis"]
    return tuple(bulk[code] for code in manifest["engine"]["components"])


def coordinates(axis):
    return tuple(round(axis["start"] + i * axis["step"], 10) for i in range(axis["count"]))


def phase_contributions(result, bulk_fractions):
    if result.status != 0 or not 0 <= result.bulk_res_norm <= REFERENCE_BALANCE_LIMIT:
        return None
    phases = {}
    for code, amount, kind, index in zip(result.ph, result.ph_frac_wt, result.ph_type, result.ph_id, strict=True):
        if not math.isfinite(amount) or amount < 0:
            return None
        if amount == 0:
            continue
        phase = result.solution_phases[index] if kind == 1 else result.pure_phases[index]
        if len(phase.comp_wt) != len(bulk_fractions) or not all(map(math.isfinite, phase.comp_wt)):
            return None
        components = phases.setdefault(code, [0.0] * len(bulk_fractions))
        # 'O' is the excess oxygen basis component. A phase can have a negative
        # value in that coordinate without having a negative total mass.
        for idx, component in enumerate(phase.comp_wt):
            components[idx] += amount * component
    balances = [sum(phase[n] for phase in phases.values()) for n in range(len(bulk_fractions))]
    error = max(abs(actual - expected) for actual, expected in zip(balances, bulk_fractions, strict=True))
    if not phases or not math.isfinite(error) or error > REFERENCE_BALANCE_LIMIT:
        return None
    return phases


def solve_rows(job):
    manifest, temperatures = job
    bulk = bulk_inputs(manifest)
    total = sum(bulk)
    fractions = [weight / total for weight in bulk]
    engine = manifest["engine"]
    pressure = coordinates(manifest["grid"]["pressure_gpa"])
    rows = []
    retries = 0
    with ExitStack() as stack:
        solvers = [
            stack.enter_context(MAGEMin(engine["database"], solver=value, optimizer=optimizer))
            for value, optimizer in ((2, 0), (0, 1), (1, 0))
        ]
        for solver in solvers:
            if list(solver.oxide_names) != engine["components"]:
                raise ValueError(f"Unexpected component order: {solver.oxide_names}")
        for temperature in temperatures:
            for p in pressure:
                record = None
                for solver in solvers:
                    result = solver.compute(p * 10, temperature, bulk, "wt")
                    if result.magemin_version.split()[0] != "2.1.0" or result.dataset != engine["endmembers"]:
                        raise ValueError(f"Unexpected reference build: {result.magemin_version}, {result.dataset}")
                    record = phase_contributions(result, fractions)
                    if record is not None:
                        break
                    retries += 1
                if record is None:
                    raise ValueError(f"Reference failed balance or convergence at {p} GPa, {temperature} °C")
                rows.append(record)
    return rows, retries


def write_grid(path, rows, components):
    names = sorted({phase for row in rows for phase in row})
    if len(names) > 255 or any(len(p.encode("ascii")) > 16 for p in names):
        raise ValueError("Phase dictionary is out of range")
    ids = {phase: index for index, phase in enumerate(names)}
    phase_data = [
        b"".join(struct.pack("<B" + "f" * components, ids[phase], *record[phase]) for phase in sorted(record))
        for record in rows
    ]
    offsets = list(accumulate(map(len, phase_data), initial=0))
    with path.open("wb") as output:
        output.write(MAGIC)
        output.write(struct.pack("<B", len(names)))
        for name in names:
            output.write(struct.pack("<B", len(name)))
            output.write(name.encode("ascii"))
        output.write(struct.pack("<" + "I" * len(offsets), *offsets))
        output.writelines(phase_data)
    return names


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--workers", type=int, default=2)
    args = parser.parse_args()
    manifest_path = args.manifest or required_reference("glen-roy-whole-rock.json")
    manifest = json.loads(manifest_path.read_text())
    temperature = coordinates(manifest["grid"]["temperature_c"])
    jobs = [(manifest, temperature[offset:offset + 5]) for offset in range(0, len(temperature), 5)]
    rows = []
    retries = 0
    with ProcessPoolExecutor(max_workers=args.workers) as pool:
        for index, (chunk, failures) in enumerate(pool.map(solve_rows, jobs), 1):
            rows.extend(chunk)
            retries += failures
            print(f"Finished {index}/{len(jobs)} temperature blocks", flush=True)
    names = write_grid(args.output, rows, len(manifest["engine"]["components"]))
    print(f"Saved {len(rows)} converged points, {retries} fallback attempts, phases {', '.join(names)}")


if __name__ == "__main__":
    main()
