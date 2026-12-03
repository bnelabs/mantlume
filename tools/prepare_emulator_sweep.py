"""Generate exact Gibbs labels and optionally fit a projected local MLP.

The exact request supplies an audited calibration. The sweep supplies disjoint
specimen IDs, measured bulk assays, source labels, and a P–T sampling domain.
All files are local and require only Python's standard library.
"""

import argparse
import hashlib
import json
import math
from pathlib import Path
import random
import statistics
import subprocess
import tempfile
from time import perf_counter


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def digest(value):
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def write_new(path, value):
    with path.open("x", encoding="utf-8") as output:
        output.write(canonical(value))


def lhs(rng, interval, count):
    lo, hi = interval
    if not math.isfinite(lo) or not math.isfinite(hi) or lo >= hi:
        raise ValueError("Use finite increasing P–T sampling bounds.")
    samples = [lo + (hi - lo) * (i + rng.random()) / count for i in range(count)]
    rng.shuffle(samples)
    return samples


def partitions(specimens, rng, reserved_test=None):
    count = len(specimens)
    if count < 24 or count > 256:
        raise ValueError("Use 24–256 independent specimens with at least nine groups per held-out split.")
    rng.shuffle(specimens)
    validation = max(9, count // 5)
    if reserved_test is not None:
        unique = set(reserved_test)
        test = [row for row in specimens if row["id"] in unique]
        remaining = [row for row in specimens if row["id"] not in unique]
        if len(test) != len(unique) or len(test) < 9 or len(remaining) <= validation or len(unique) != len(reserved_test):
            raise ValueError("Reserve at least nine known, distinct test IDs and leave sufficient training and calibration specimens.")
        return {
            "train": remaining[:-validation],
            "calibration": remaining[-validation:],
            "test": test,
        }
    return {
        "train": specimens[: count - 2 * validation],
        "calibration": specimens[count - 2 * validation : count - validation],
        "test": specimens[count - validation :],
    }


def run_cli(binary, arguments):
    completed = subprocess.run([str(binary), *map(str, arguments)], check=True, capture_output=True)
    return json.loads(completed.stdout)


def sweep(binary, template, design, calibration_file=None):
    rng = random.Random(design["seed"])
    calibration = template["calibration"]
    if isinstance(calibration, str):
        if calibration_file is None or file_sha256(calibration_file) != template["calibration_sha256"]:
            raise ValueError("Pass the exact pinned calibration file with --calibration-file.")
        calibration = json.loads(calibration_file.read_text(encoding="utf-8"))
    oxides = calibration["oxide_order"]
    count = design["samples_per_specimen"]
    if not isinstance(count, int) or not 2 <= count <= 64:
        raise ValueError("Use 2–64 samples_per_specimen.")
    specimens = list(design["specimens"])
    ids = [row["id"] for row in specimens]
    if len(set(ids)) != len(ids):
        raise ValueError("Specimen IDs must be unique.")
    inputs = [row["bulk_wt_percent"] for row in specimens]
    if len({digest(bulk) for bulk in inputs}) != len(inputs):
        raise ValueError("Assign identical reported bulk assays to a single specimen group.")
    if len(specimens) * count > 4096:
        raise ValueError("The sweep is limited to 4,096 exact evaluations.")
    stamps = None
    splits = {}
    phases = sorted(calibration["phases"])
    with tempfile.TemporaryDirectory(prefix="palikoi-emulator-") as scratch:
        request = Path(scratch, "exact.json")
        for split, groups in partitions(specimens, rng, design.get("reserved_test_specimens")).items():
            rows = []
            for specimen in groups:
                pressures = lhs(rng, design["pressure_gpa"], count)
                temperatures = lhs(rng, design["temperature_c"], count)
                bulk = specimen["bulk_wt_percent"]
                total = sum(bulk.values())
                for pressure, temperature in zip(pressures, temperatures, strict=True):
                    if not specimen["source"].strip():
                        raise ValueError("Every specimen requires a cited source.")
                    case = {
                        **template,
                        "bulk_wt_percent": bulk,
                        "source": specimen["source"],
                        "waypoints": [{"pressure_gpa": pressure, "temperature_c": temperature}],
                    }
                    case.pop("retained_phases", None)
                    request.write_text(canonical(case), encoding="utf-8")
                    exact = run_cli(binary, ["experiment", request])
                    metadata = (exact["app_version"], exact["result"]["calibration_sha256"])
                    if stamps is None:
                        stamps = metadata
                    if stamps != metadata:
                        raise ValueError("The exact engine or calibration changed during the sweep.")
                    frame = exact["result"]["frames"][0]
                    if frame["reached_search_limit"]:
                        deficit = frame["tested_tangent_deficit_kj_per_kg"]
                        raise ValueError(
                            f"Exact label reached the search limit for {specimen['id']} "
                            f"at {pressure:.8g} GPa and {temperature:.8g} °C "
                            f"with a tested deficit of {deficit:.8g} kJ/kg."
                        )
                    assemblage = {p["phase"]: p for p in frame["assemblage"]}
                    targets = []
                    for phase in phases:
                        record = assemblage.get(phase, {})
                        inventory = record.get("components_kg_per_initial_kg", {})
                        targets.extend([inventory.get(oxide, 0.0) for oxide in oxides])
                        targets.append(float(record.get("fraction_in_equilibrium", 0.0) >= 0.001))
                    rows.append({
                        "specimen": specimen["id"],
                        "source": specimen["source"],
                        "input": [pressure, temperature, *(bulk.get(key, 0.0) / total for key in oxides)],
                        "targets": targets,
                        "exact_request_sha256": exact["request_sha256"],
                    })
            splits[split] = rows
    dataset = {
        "format": "palikoi-emulator-dataset/1",
        "exact_engine_version": stamps[0],
        "exact_binary_sha256": file_sha256(binary),
        "calibration_sha256": stamps[1],
        "design_sha256": digest(design),
        "sample_design": "per-specimen Latin hypercube with disjoint specimen splits",
        "seed": design["seed"],
        "input_order": ["pressure_gpa", "temperature_c", *oxides],
        "pressure_gpa": design["pressure_gpa"],
        "temperature_c": design["temperature_c"],
        "phases": phases,
        "splits_sha256": {name: digest(rows) for name, rows in splits.items()},
        "splits": splits,
    }
    required = {
        code: 2 + oxides.index(phase["requires_oxide"])
        for code, phase in calibration["phases"].items() if "requires_oxide" in phase
    }
    if required:
        dataset["phase_required_feature"] = required
    return dataset


def file_sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def affine(layer, x):
    return [b + sum(a * v for a, v in zip(row, x, strict=True))
            for row, b in zip(layer["weights"], layer["bias"], strict=True)]


def sigmoid(x):
    return 1 / (1 + math.exp(-max(-500, min(500, x))))


def project(values, mass):
    if mass == 0:
        return [0.0] * len(values)
    top = max(values)
    values = [value - top for value in values]
    accumulated = threshold = 0.0
    for i, value in enumerate(sorted(values, reverse=True), 1):
        accumulated += value
        candidate = (accumulated - mass) / i
        if value <= candidate:
            break
        threshold = candidate
    projected = [max(0, value - threshold) for value in values]
    largest = max(range(len(projected)), key=projected.__getitem__)
    projected[largest] += mass - sum(projected)
    return projected


def normalized(features, weights):
    return [2 * (v - lo) / (hi - lo) - 1
            for v, lo, hi in zip(features, weights["lower"], weights["upper"], strict=True)]


def distance(x, weights):
    return math.sqrt(sum(((a - b) / sigma) ** 2
                         for a, b, sigma in zip(x, weights["mean_normalized"],
                                                weights["standard_deviation_normalized"], strict=True)))


def predicted_modes(features, weights):
    x = normalized(features, weights)
    hidden = [max(0, value) for value in affine(weights["hidden"], x)]
    result = affine(weights["output"], hidden)
    block = len(features) - 1
    phases = weights["phases"]
    required = weights.get("phase_required_feature", {})
    eligible = [i for i, phase in enumerate(phases) if phase not in required or features[required[phase]] > 0]
    modes = [0.0] * len(phases)
    if not eligible:
        raise ValueError("No emulator output phases are eligible for the selected bulk.")
    for index, bulk in enumerate(features[2:]):
        projected = project([result[i * block + index] for i in eligible], bulk)
        for i, value in zip(eligible, projected, strict=True):
            modes[i] += value
    return modes


def exact_modes(row, phases):
    block = len(row["input"]) - 1
    return [sum(row["targets"][i * block : (i + 1) * block - 1]) for i in range(phases)]


def fit(dataset, epochs, hidden_size, nominal=0.90, phase_mode_loss=0.0):
    rng = random.Random(dataset["seed"] ^ 0x888AE14)
    train = dataset["splits"]["train"].copy()
    column = list(zip(*(row["input"] for row in train), strict=True))
    inputs = len(column)
    outputs = len(train[0]["targets"])
    lower = [dataset["pressure_gpa"][0], dataset["temperature_c"][0], *(min(c) for c in column[2:])]
    upper = [dataset["pressure_gpa"][1], dataset["temperature_c"][1], *(max(c) for c in column[2:])]
    for i, span in enumerate(zip(lower, upper, strict=True)):
        if span[0] == span[1]:
            lower[i] -= 1e-9
            upper[i] += 1e-9
    hidden = {
        "weights": [[rng.uniform(-0.15, 0.15) for _ in column] for _ in range(hidden_size)],
        "bias": [0.1] * hidden_size,
    }
    block = inputs - 1
    output = {
        "weights": [[0.0] * hidden_size for _ in range(outputs)],
        "bias": [0.0 if (i + 1) % block == 0 else statistics.mean(row["targets"][i] for row in train)
                 for i in range(outputs)],
    }
    weights = {
        "format": "palikoi-emulator-weights/1",
        "exact_engine_version": dataset["exact_engine_version"],
        "calibration_sha256": dataset["calibration_sha256"],
        "dataset_sha256": digest(dataset),
        "lower": lower, "upper": upper,
        "phases": dataset["phases"], "hidden": hidden, "output": output,
    }
    if "phase_required_feature" in dataset:
        weights["phase_required_feature"] = dataset["phase_required_feature"]
    transformed = [(normalized(row["input"], weights), row["targets"]) for row in train]
    coordinates = list(zip(*(x for x, _ in transformed), strict=True))
    weights["mean_normalized"] = [statistics.mean(c) for c in coordinates]
    weights["standard_deviation_normalized"] = [max(statistics.pstdev(c), 0.01) for c in coordinates]
    # A small training-domain guard accompanies the independent conformal error calibration.
    weights["maximum_diagonal_mahalanobis"] = max(distance(x, weights) for x, _ in transformed) * 1.2
    for epoch in range(epochs):
        rng.shuffle(transformed)
        rate = 0.025 / (1 + 0.05 * epoch)
        for x, target in transformed:
            h = [max(0, value) for value in affine(hidden, x)]
            y = affine(output, h)
            delta = [v - t for v, t in zip(y, target, strict=True)]
            for first in range(0, outputs, block):
                presence = first + block - 1
                if phase_mode_loss:
                    mode_gradient = phase_mode_loss * sum(delta[first:presence])
                    for oxide in range(first, presence):
                        delta[oxide] += mode_gradient
                delta[presence] = 0.05 * (sigmoid(y[presence]) - target[presence])
            back = [sum(delta[i] * output["weights"][i][j] for i in range(outputs)) if v > 0 else 0.0
                    for j, v in enumerate(h)]
            for layer, estimates, previous in [(output, delta, h), (hidden, back, x)]:
                for i, error in enumerate(estimates):
                    layer["bias"][i] -= rate * error
                    for j, value in enumerate(previous):
                        layer["weights"][i][j] -= rate * error * value
    return calibrate(dataset, weights, nominal)


def calibrate(dataset, weights, nominal, content_confidence=None):
    weights = dict(weights, dataset_sha256=digest(dataset))
    weights.pop("calibration_content_confidence", None)
    weights.pop("calibration_order_statistic_rank", None)
    per_specimen = {}
    phases = len(weights["phases"])
    for row in dataset["splits"]["calibration"]:
        error = max(abs(a - b) for a, b in zip(predicted_modes(row["input"], weights),
                                               exact_modes(row, phases), strict=True))
        per_specimen[row["specimen"]] = max(per_specimen.get(row["specimen"], 0.0), error)
    calibration = sorted(per_specimen.values())
    rank = math.ceil(nominal * (len(calibration) + 1))
    if content_confidence is not None:
        # Select the order statistic that exceeds the population nominal
        # quantile with the requested one-sided binomial confidence.
        count = len(calibration)
        probability = 0.0
        for hits in range(count):
            probability += math.comb(count, hits) * nominal**hits * (1.0 - nominal)**(count - hits)
            if probability >= content_confidence:
                rank = max(rank, hits + 1)
                break
        else:
            raise ValueError("Use more independent specimens for the requested content confidence.")
        weights["calibration_content_confidence"] = content_confidence
        weights["calibration_order_statistic_rank"] = rank
    if rank > len(calibration):
        raise ValueError("The requested conformal rank needs more calibration specimens.")
    weights["nominal_coverage"] = nominal
    weights["calibration_specimens"] = len(calibration)
    weights["conformal_half_width_phase_fraction"] = calibration[rank - 1]
    return weights


def benchmark(dataset, weights):
    phases = len(weights["phases"])
    rows = dataset["splits"]["test"]
    squared = agreements = decisions = outside = 0
    per_specimen = {}
    start = perf_counter()
    for row in rows:
        x = normalized(row["input"], weights)
        outside += int(any(abs(v) > 1 for v in x) or distance(x, weights) > weights["maximum_diagonal_mahalanobis"])
        modeled = predicted_modes(row["input"], weights)
        exact = exact_modes(row, phases)
        errors = [abs(a - b) for a, b in zip(modeled, exact, strict=True)]
        squared += sum(error * error for error in errors)
        agreements += sum((a >= 0.001) == (b >= 0.001) for a, b in zip(modeled, exact, strict=True))
        decisions += phases
        specimen = row["specimen"]
        per_specimen[specimen] = max(per_specimen.get(specimen, 0.0), *errors)
    elapsed = perf_counter() - start
    width = weights["conformal_half_width_phase_fraction"]
    report = {
        "format": "palikoi-emulator-held-out-benchmark/1",
        "dataset_sha256": digest(dataset),
        "weights_sha256": digest(weights),
        "test_specimens": len(per_specimen),
        "test_samples": len(rows),
        "modal_fraction_rmse": math.sqrt(squared / decisions),
        "phase_presence_agreement_at_0_001": agreements / decisions,
        "empirical_simultaneous_coverage_by_specimen": sum(error <= width for error in per_specimen.values()) / len(per_specimen),
        "in_design_rows_outside_emulator_domain": outside,
        "python_projected_inference_seconds_per_row": elapsed / len(rows),
        "max_phase_fraction_conformal_half_width": width,
        "nominal_coverage": weights["nominal_coverage"],
    }
    for name in ("calibration_content_confidence", "calibration_order_statistic_rank"):
        if name in weights:
            report[name] = weights[name]
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("palikoi", type=Path)
    parser.add_argument("exact_template", type=Path)
    parser.add_argument("sweep_design", type=Path)
    parser.add_argument("dataset_output", type=Path)
    parser.add_argument("--weights", type=Path)
    parser.add_argument("--benchmark", type=Path)
    parser.add_argument("--calibration-file", type=Path, help="Pin-checked phase metadata for a named calibration.")
    parser.add_argument("--epochs", type=int, default=40)
    parser.add_argument("--hidden", type=int, default=16)
    parser.add_argument("--nominal-coverage", type=float, choices=(0.90, 0.95), default=0.90)
    parser.add_argument("--phase-mode-loss", type=float, default=0.0,
                        help="Additional squared-error weight on phase totals before mass projection.")
    args = parser.parse_args()
    requested = [p.resolve() for p in (args.dataset_output, args.weights, args.benchmark) if p]
    if len(set(requested)) != len(requested) or any(path.exists() for path in requested):
        parser.error("Choose distinct new output files.")
    if args.benchmark and not args.weights:
        parser.error("--benchmark requires --weights.")
    if not 1 <= args.epochs <= 1000 or not 2 <= args.hidden <= 128:
        parser.error("Choose bounded epoch and hidden-layer sizes.")
    if not 0.0 <= args.phase_mode_loss <= 0.5:
        parser.error("Choose a phase-mode loss weight between 0 and 0.5.")
    template = json.loads(args.exact_template.read_text())
    design = json.loads(args.sweep_design.read_text())
    dataset = sweep(args.palikoi.resolve(), template, design, args.calibration_file)
    write_new(args.dataset_output, dataset)
    if args.weights:
        weights = fit(dataset, args.epochs, args.hidden, args.nominal_coverage, args.phase_mode_loss)
        report = benchmark(dataset, weights)
        accepted = report["empirical_simultaneous_coverage_by_specimen"] >= args.nominal_coverage
        weights["validation_status"] = "coverage-gate-passed" if accepted else "coverage-gate-failed"
        report["weights_sha256"] = digest(weights)
        report["validation_status"] = weights["validation_status"]
        write_new(args.weights, weights)
        if args.benchmark:
            write_new(args.benchmark, report)


if __name__ == "__main__":
    main()
