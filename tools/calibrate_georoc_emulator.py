"""Recalibrate a frozen emulator with independent specimen labels.

The first dataset's test groups become calibration data. Its original training
and calibration specimens are excluded from the new validation design. The
additional exact sweep contributes its non-test groups to calibration.
"""

import argparse
import json
from pathlib import Path

from prepare_emulator_sweep import benchmark, calibrate, digest, write_new


def identities(dataset):
    return {row["specimen"] for rows in dataset["splits"].values() for row in rows}


def bulk_fingerprints(dataset):
    # Exclude volatile/redox columns (H2O, O, and derived fe3_fraction) so hydrated/oxidized variants of the
    # same specimen still map to one dry-oxide specimen group and cannot leak across splits.
    order = dataset.get("input_order", [])
    drop_indices = {i for i, col in enumerate(order) if col in ("H2O", "O", "fe3_fraction")}
    return {
        tuple(v for idx, v in enumerate(row["input"]) if idx >= 2 and idx not in drop_indices)
        for rows in dataset["splits"].values()
        for row in rows
    }


def combine(original, supplemental):
    for field in (
        "format", "exact_engine_version", "exact_binary_sha256", "calibration_sha256",
        "input_order", "pressure_gpa", "temperature_c", "phases", "phase_required_feature",
    ):
        if original.get(field) != supplemental.get(field):
            raise ValueError(f"The exact sweeps disagree on {field}.")
    if identities(original) & identities(supplemental):
        raise ValueError("The supplemental sweep repeats a specimen from the original sweep.")
    if bulk_fingerprints(original) & bulk_fingerprints(supplemental):
        raise ValueError("The supplemental sweep repeats a bulk assay from the original sweep.")
    splits = {
        "train": original["splits"]["train"],
        "calibration": (
            original["splits"]["test"]
            + supplemental["splits"]["train"]
            + supplemental["splits"]["calibration"]
        ),
        "test": supplemental["splits"]["test"],
    }
    source_datasets = {"frozen_fit": digest(original), "supplemental": digest(supplemental)}
    return {
        **original,
        "design_sha256": digest(source_datasets),
        "sample_design": "Frozen fit with specimen-disjoint recalibration and independent test splits",
        "source_datasets_sha256": source_datasets,
        "splits": splits,
        "splits_sha256": {name: digest(rows) for name, rows in splits.items()},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("original_dataset", "fitted_weights", "supplemental_dataset", "new_output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    original = json.loads(args.original_dataset.read_text(encoding="utf-8"))
    frozen = json.loads(args.fitted_weights.read_text(encoding="utf-8"))
    supplemental = json.loads(args.supplemental_dataset.read_text(encoding="utf-8"))
    if frozen["dataset_sha256"] != digest(original):
        raise ValueError("The frozen model does not match the supplied original dataset.")
    dataset = combine(original, supplemental)
    args.new_output.mkdir()
    write_new(args.new_output / "dataset.json", dataset)
    for label, confidence in (("standard", None), ("confidence-95", 0.95)):
        weights = calibrate(dataset, frozen, nominal=0.90, content_confidence=confidence)
        report = benchmark(dataset, weights)
        passed = report["empirical_simultaneous_coverage_by_specimen"] >= report["nominal_coverage"]
        weights["validation_status"] = "coverage-gate-passed" if passed else "coverage-gate-failed"
        report["weights_sha256"] = digest(weights)
        report["validation_status"] = weights["validation_status"]
        write_new(args.new_output / f"{label}-weights.json", weights)
        write_new(args.new_output / f"{label}-benchmark.json", report)


if __name__ == "__main__":
    main()
