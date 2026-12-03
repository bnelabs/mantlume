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
            h2o_domain = design.get("h2o_wt_percent")
            fe3_domain = design.get("fe3_fraction")
            hydrous_redox = bool(design.get("hydrous_redox") or h2o_domain or fe3_domain)
            for specimen in groups:
                pressures = lhs(rng, design["pressure_gpa"], count)
                temperatures = lhs(rng, design["temperature_c"], count)
                waters = lhs(rng, h2o_domain, count) if h2o_domain else [None] * count
                fe3s = lhs(rng, fe3_domain, count) if fe3_domain else [None] * count
                base_bulk = specimen["bulk_wt_percent"]
                for pressure, temperature, h2o_wt, fe3_frac in zip(
                    pressures, temperatures, waters, fe3s, strict=True
                ):
                    if not specimen["source"].strip():
                        raise ValueError("Every specimen requires a cited source.")
                    bulk = dict(base_bulk)
                    if h2o_wt is not None and "H2O" in oxides:
                        bulk["H2O"] = h2o_wt
                    if fe3_frac is not None and "O" in oxides and "FeO" in bulk:
                        fe_moles = bulk["FeO"] / 71.844
                        bulk["O"] = 0.5 * fe_moles * fe3_frac * 15.999
                    total = sum(bulk.values())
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
                    norm_bulk = [bulk.get(key, 0.0) / total for key in oxides]
                    feat = [pressure, temperature, *norm_bulk]
                    if hydrous_redox:
                        feo_n = bulk.get("FeO", 0.0) / total
                        o_n = bulk.get("O", 0.0) / total
                        fe_mol_n = feo_n / 71.844
                        derived_fe3 = ((2.0 * o_n / 15.999) / fe_mol_n) if fe_mol_n > 1e-12 else 0.0
                        feat.append(max(0.0, min(1.0, derived_fe3)))
                    rows.append({
                        "specimen": specimen["id"],
                        "source": specimen["source"],
                        "input": feat,
                        "targets": targets,
                        "exact_request_sha256": exact["request_sha256"],
                    })
            splits[split] = rows
    input_order = ["pressure_gpa", "temperature_c", *oxides]
    if design.get("hydrous_redox") or design.get("h2o_wt_percent") or design.get("fe3_fraction"):
        input_order.append("fe3_fraction")
    dataset = {
        "format": "palikoi-emulator-dataset/1",
        "exact_engine_version": stamps[0],
        "exact_binary_sha256": file_sha256(binary),
        "calibration_sha256": stamps[1],
        "design_sha256": digest(design),
        "sample_design": "per-specimen Latin hypercube with disjoint specimen splits",
        "seed": design["seed"],
        "input_order": input_order,
        "pressure_gpa": design["pressure_gpa"],
        "temperature_c": design["temperature_c"],
        "phases": phases,
        "splits_sha256": {name: digest(rows) for name, rows in splits.items()},
        "splits": splits,
    }
    if design.get("h2o_wt_percent"):
        dataset["h2o_wt_percent_range"] = design["h2o_wt_percent"]
    if design.get("fe3_fraction"):
        dataset["fe3_fraction_range"] = design["fe3_fraction"]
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


def _invert_regularized_cov(coords, ridge=1e-4):
    """Computes mean vector and regularized inverse covariance matrix via Gauss-Jordan."""
    n_pts = len(coords)
    dim = len(coords[0])
    mean = [sum(pt[j] for pt in coords) / n_pts for j in range(dim)]
    cov = [[0.0] * dim for _ in range(dim)]
    denom = max(n_pts - 1, 1)
    for pt in coords:
        diff = [pt[j] - mean[j] for j in range(dim)]
        for i in range(dim):
            for j in range(i, dim):
                cov[i][j] += diff[i] * diff[j] / denom
    for i in range(dim):
        for j in range(i):
            cov[i][j] = cov[j][i]
        cov[i][i] += ridge
    # Gauss-Jordan inversion with partial pivoting
    aug = [cov[i][:] + [1.0 if i == j else 0.0 for j in range(dim)] for i in range(dim)]
    for col in range(dim):
        piv = max(range(col, dim), key=lambda r: abs(aug[r][col]))
        aug[col], aug[piv] = aug[piv], aug[col]
        diag = aug[col][col]
        if abs(diag) < 1e-12:
            diag = 1e-12
        inv_diag = 1.0 / diag
        for k in range(2 * dim):
            aug[col][k] *= inv_diag
        for r in range(dim):
            if r != col and aug[r][col] != 0.0:
                fac = aug[r][col]
                for k in range(2 * dim):
                    aug[r][k] -= fac * aug[col][k]
    prec = [row[dim:] for row in aug]
    return mean, prec


def full_mahalanobis(x, weights):
    mean = weights["mean_normalized"]
    prec = weights["precision_matrix"]
    diff = [a - b for a, b in zip(x, mean, strict=True)]
    quad = sum(diff[i] * prec[i][j] * diff[j] for i in range(len(diff)) for j in range(len(diff)))
    return math.sqrt(max(0.0, quad))


def compute_hull_halfspaces(coords, seed, directions=32):
    """Builds supporting axis and seeded random-direction halfspaces enclosing normalized coords."""
    dim = len(coords[0])
    rng = random.Random(seed ^ 0x48554C4C)
    normals = []
    offsets = []
    # Axis-aligned + and - bounds
    for i in range(dim):
        for sign in (1.0, -1.0):
            vec = [0.0] * dim
            vec[i] = sign
            normals.append(vec)
            offsets.append(max(sum(pt[k] * vec[k] for k in range(dim)) for pt in coords) + 1e-6)
    # Deterministic oblique separating hyperplanes to detect corner extrapolation inside hypercube
    for _ in range(directions):
        raw = [rng.gauss(0.0, 1.0) for _ in range(dim)]
        norm = math.sqrt(sum(v * v for v in raw)) or 1.0
        vec = [v / norm for v in raw]
        normals.append(vec)
        offsets.append(max(sum(pt[k] * vec[k] for k in range(dim)) for pt in coords) + 1e-6)
    return normals, offsets


def distance(x, weights):
    return math.sqrt(sum(((a - b) / sigma) ** 2
                         for a, b, sigma in zip(x, weights["mean_normalized"],
                                                weights["standard_deviation_normalized"], strict=True)))


def is_out_of_domain(x, features, weights):
    if any(abs(v) > 1.0 for v in x) or distance(x, weights) > weights["maximum_diagonal_mahalanobis"]:
        return True
    if weights.get("format") == "palikoi-emulator-weights/2":
        if "precision_matrix" in weights and full_mahalanobis(x, weights) > weights["maximum_mahalanobis"]:
            return True
        if "hull_normals" in weights and "hull_offsets" in weights:
            for nv, off in zip(weights["hull_normals"], weights["hull_offsets"], strict=True):
                if sum(a * b for a, b in zip(x, nv, strict=True)) > off + 1e-9:
                    return True
        if "h2o_wt_percent_range" in weights:
            # H2O weight percent in normalized bulk if present
            pass
    return False


def predicted_modes(features, weights):
    x = normalized(features, weights)
    if weights.get("format") == "palikoi-emulator-weights/2" and "hidden_layers" in weights:
        act = x
        for layer in weights["hidden_layers"]:
            act = [max(0.0, value) for value in affine(layer, act)]
        result = affine(weights["output"], act)
    else:
        hidden = [max(0, value) for value in affine(weights["hidden"], x)]
        result = affine(weights["output"], hidden)
    n_oxides = len(weights["output"]["bias"]) // len(weights["phases"]) - 1
    block = n_oxides + 1
    phases = weights["phases"]
    required = weights.get("phase_required_feature", {})
    eligible = [i for i, phase in enumerate(phases) if phase not in required or features[required[phase]] > 0]
    modes = [0.0] * len(phases)
    if not eligible:
        raise ValueError("No emulator output phases are eligible for the selected bulk.")
    for index, bulk in enumerate(features[2 : 2 + n_oxides]):
        projected = project([result[i * block + index] for i in eligible], bulk)
        for i, value in zip(eligible, projected, strict=True):
            modes[i] += value
    return modes


def exact_modes(row, phases):
    block = len(row["targets"]) // phases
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


def fit_v2(dataset, epochs, hidden_sizes=(32, 24), nominal=0.90, phase_mode_loss=0.10):
    """Trains a multi-layer hydrous/redox ReLU MLP with full Mahalanobis + convex-hull OOD guards."""
    rng = random.Random(dataset["seed"] ^ 0xA1B2C3D4)
    train = dataset["splits"]["train"].copy()
    column = list(zip(*(row["input"] for row in train), strict=True))
    inputs = len(column)
    outputs = len(train[0]["targets"])
    n_phases = len(dataset["phases"])
    block = outputs // n_phases
    lower = [dataset["pressure_gpa"][0], dataset["temperature_c"][0], *(min(c) for c in column[2:])]
    upper = [dataset["pressure_gpa"][1], dataset["temperature_c"][1], *(max(c) for c in column[2:])]
    for i, span in enumerate(zip(lower, upper, strict=True)):
        if span[0] == span[1]:
            lower[i] -= 1e-9
            upper[i] += 1e-9

    hidden_layers = []
    vel_layers = []
    in_dim = inputs
    for size in hidden_sizes:
        scale = math.sqrt(2.0 / max(in_dim, 1)) * 0.25
        layer = {
            "weights": [[rng.uniform(-scale, scale) for _ in range(in_dim)] for _ in range(size)],
            "bias": [0.05] * size,
        }
        hidden_layers.append(layer)
        vel_layers.append({"weights": [[0.0] * in_dim for _ in range(size)], "bias": [0.0] * size})
        in_dim = size

    output = {
        "weights": [[0.0] * in_dim for _ in range(outputs)],
        "bias": [0.0 if (i + 1) % block == 0 else statistics.mean(row["targets"][i] for row in train)
                 for i in range(outputs)],
    }
    vel_out = {"weights": [[0.0] * in_dim for _ in range(outputs)], "bias": [0.0] * outputs}

    weights = {
        "format": "palikoi-emulator-weights/2",
        "exact_engine_version": dataset["exact_engine_version"],
        "calibration_sha256": dataset["calibration_sha256"],
        "dataset_sha256": digest(dataset),
        "lower": lower,
        "upper": upper,
        "phases": dataset["phases"],
        "hidden_layers": hidden_layers,
        "output": output,
    }
    for opt_key in ("phase_required_feature", "h2o_wt_percent_range", "fe3_fraction_range"):
        if opt_key in dataset:
            weights[opt_key] = dataset[opt_key]

    transformed = [(normalized(row["input"], weights), row["targets"]) for row in train]
    norm_coords = [x for x, _ in transformed]
    coordinates = list(zip(*norm_coords, strict=True))
    mean_vec, prec = _invert_regularized_cov(norm_coords)
    hull_normals, hull_offsets = compute_hull_halfspaces(norm_coords, dataset["seed"])
    weights["mean_normalized"] = mean_vec
    weights["standard_deviation_normalized"] = [max(statistics.pstdev(c), 0.01) for c in coordinates]
    weights["maximum_diagonal_mahalanobis"] = max(distance(x, weights) for x in norm_coords) * 1.25
    weights["precision_matrix"] = prec
    weights["maximum_mahalanobis"] = max(full_mahalanobis(x, weights) for x in norm_coords) * 1.15
    weights["hull_normals"] = hull_normals
    weights["hull_offsets"] = hull_offsets

    momentum = 0.85
    for epoch in range(epochs):
        rng.shuffle(transformed)
        rate = 0.03 / (1.0 + 0.04 * epoch)
        for x, target in transformed:
            acts = [x]
            cur = x
            for layer in hidden_layers:
                cur = [max(0.0, v) for v in affine(layer, cur)]
                acts.append(cur)
            y = affine(output, cur)
            grad = [v - t for v, t in zip(y, target, strict=True)]
            for first in range(0, outputs, block):
                presence = first + block - 1
                if phase_mode_loss:
                    mode_grad = phase_mode_loss * sum(grad[first:presence])
                    for ox in range(first, presence):
                        grad[ox] += mode_grad
                grad[presence] = 0.05 * (sigmoid(y[presence]) - target[presence])

            # Backprop output layer
            next_grad = [
                sum(grad[i] * output["weights"][i][j] for i in range(outputs))
                for j in range(len(cur))
            ]
            for i, err in enumerate(grad):
                vel_out["bias"][i] = momentum * vel_out["bias"][i] + rate * err
                output["bias"][i] -= vel_out["bias"][i]
                for j, val in enumerate(cur):
                    vel_out["weights"][i][j] = momentum * vel_out["weights"][i][j] + rate * err * val
                    output["weights"][i][j] -= vel_out["weights"][i][j]

            # Backprop ReLU hidden layers in reverse
            cur_grad = next_grad
            for lidx in range(len(hidden_layers) - 1, -1, -1):
                h_out = acts[lidx + 1]
                h_in = acts[lidx]
                relu_grad = [g if v > 0.0 else 0.0 for g, v in zip(cur_grad, h_out, strict=True)]
                layer = hidden_layers[lidx]
                vlayer = vel_layers[lidx]
                prev_grad = [
                    sum(relu_grad[i] * layer["weights"][i][j] for i in range(len(h_out)))
                    for j in range(len(h_in))
                ]
                for i, err in enumerate(relu_grad):
                    vlayer["bias"][i] = momentum * vlayer["bias"][i] + rate * err
                    layer["bias"][i] -= vlayer["bias"][i]
                    for j, val in enumerate(h_in):
                        vlayer["weights"][i][j] = momentum * vlayer["weights"][i][j] + rate * err * val
                        layer["weights"][i][j] -= vlayer["weights"][i][j]
                cur_grad = prev_grad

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
        outside += int(is_out_of_domain(x, row["input"], weights))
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
    parser.add_argument("--format", choices=("v1", "v2"), default="v1",
                        help="Weights schema version (v1 legacy 1-layer MLP or v2 multi-layer hydrous/redox MLP).")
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
        if args.format == "v2":
            weights = fit_v2(
                dataset,
                args.epochs,
                (max(args.hidden, 16), max(args.hidden // 2, 12)),
                args.nominal_coverage,
                args.phase_mode_loss,
            )
        else:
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
