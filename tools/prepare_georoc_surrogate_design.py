#!/usr/bin/env python3
"""Rebuild the published GEOROC holdout design from the pinned publisher tables."""

import argparse
import csv
import json
from pathlib import Path

from prepare_emulator_sweep import digest, file_sha256


def prepare(manifest, tables):
    specimens = {}
    wanted = set(manifest["ordered_specimen_ids"])
    for source, table in zip(manifest["publisher_tables"], tables, strict=True):
        if file_sha256(table) != source["sha256"]:
            raise ValueError(f"Publisher table digest differs for {table}.")
        with table.open(encoding="latin-1", newline="") as stream:
            for row in csv.DictReader(stream):
                specimen = (row["UNIQUE_ID"] or "").strip()
                if specimen not in wanted:
                    continue
                bulk = {
                    name: float(row[f"{name.upper()}(WT%)"].strip() or 0.0)
                    for name in ("SiO2", "Al2O3", "CaO", "MgO", "K2O", "Na2O", "TiO2", "Cr2O3")
                }
                iron = row["FEOT(WT%)"].strip() or row["FEO(WT%)"].strip()
                bulk["FeO"] = float(iron) if iron else float(row["FE2O3(WT%)"]) * 2 * 71.844 / 159.687
                bulk["O"] = bulk["FeO"] / 71.844 * 15.999 * 0.10 / 2
                bulk["H2O"] = 0.0
                source_label = (
                    f"GEOROC specimen {row['SAMPLE NAME'].strip()} #{specimen}, "
                    f"doi:{source['doi']} sha256 {source['sha256']}. "
                    "Dry and Fe3/Fe=0.10 are modeled assumptions."
                )
                if specimen in specimens:
                    raise ValueError(f"Publisher row ID {specimen} occurs twice.")
                specimens[specimen] = {"id": specimen, "source": source_label, "bulk_wt_percent": bulk}
    design = {
        **manifest["sampling"],
        "specimens": [specimens[key] for key in manifest["ordered_specimen_ids"]],
        "reserved_test_specimens": manifest["reserved_test_specimens"],
    }
    if digest(design) != manifest["design_sha256"]:
        raise ValueError("The prepared design differs from the published benchmark pin.")
    return design


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("part1", type=Path)
    parser.add_argument("part2", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--manifest", type=Path,
        default=Path(__file__).resolve().parents[1] / "tests/fixtures/georoc-emulator-benchmark.json",
    )
    parser.add_argument("--cohort", choices=("initial", "refit", "supplemental"), default="initial")
    args = parser.parse_args()
    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    if args.cohort != "initial":
        manifest = {**manifest, **manifest["additional_designs"][args.cohort]}
    design = prepare(manifest, [args.part1, args.part2])
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(design, output, ensure_ascii=False, allow_nan=False)


if __name__ == "__main__":
    main()
