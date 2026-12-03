#!/usr/bin/env python3
"""Rebuild a bounded, attributed IHFC v2026.03 study pack offline."""

import argparse
import csv
from hashlib import file_digest
import json
from math import isclose, isfinite
from pathlib import Path
import subprocess

DOI = "https://doi.org/10.5880/fidgeo.2024.014"
SHEET = "GHFDB R20024 v.2026.03"
WORKBOOK = "2e9ceca59d2927fe7f984698b05249e5778f629d73fe5e397c1bc710cee3222d"
WORKBOOK_EXTRACT_FORMATS = ("palikoi-workbook-extract/1", "mantlume-workbook-extract/1")
TEXT_EXPORT = "4ec9134758ea41930ee6a6dd496bcef49da68e4c6d9ec825d27fec54c4d9a00d"
RECORD_IDS = {5031: "R24-005025", 37170: "R24-037164", 37172: "R24-037166"}
M0027A_RECORD_IDS = {
    25367: "R24-025361",  # Atlantic City
    25391: "R24-025385",  # Forked River
    30711: "R24-030705",  # Offshore COST-B-2
    30712: "R24-030706",  # Offshore COST-B-3
}
COLUMNS = {
    "A": ("q", float, False),
    "B": ("q_uncertainty", float, True),
    "C": ("name", str, False),
    "D": ("lat_NS", float, False),
    "E": ("long_EW", float, False),
    "N": ("qc", float, True),
    "T": ("publication_reference", str, False),
    "BO": ("ID", str, False),
}
PACK_ID = "ihfc-heat-flow-control"

def digest(path):
    with path.open("rb") as file:
        return file_digest(file, "sha256").hexdigest()

def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

def independent_rows(path, record_ids):
    with path.open(encoding="latin-1", newline="") as file:
        table = csv.reader((line for line in file if not line.startswith("#")), delimiter="\t")
        for _ in range(5):
            next(table)
        fields = next(table)
        return {row: dict(zip(fields, values, strict=True)) for row, values in enumerate(table, 7)
                if row in record_ids}

def observation(row, independent, record_ids):
    number = row["row"]
    cells = {cell["cell"]: cell for cell in row["cells"]}
    selected, original = {}, {}
    for column, (field, parse, nullable) in COLUMNS.items():
        cell = cells.get(f"{column}{number}")
        expected = independent[field]
        if expected == "" and nullable and (cell is None or cell["kind"] == "empty"):
            selected[field] = None
            continue
        if cell is None or cell["formula"] is not None or cell["kind"] not in ("number", "text"):
            raise ValueError(f"Cell {column}{number} does not contain a supported observation.")
        raw = cell["value"]
        selected[field] = parse(raw)
        original[cell["cell"]] = cell
        if parse is float and (not isfinite(selected[field]) or not isclose(selected[field], float(expected), abs_tol=1e-12)):
            raise ValueError(f"Cell {column}{number} differs from the independent text export.")
        if parse is str and (cell["kind"] != "text" or raw != expected):
            raise ValueError(f"Cell {column}{number} differs from the independent text export.")
    if selected["ID"] != record_ids[number]:
        raise ValueError(f"Row {number} has a different publisher record identity.")
    selected.update(
        source_cells_json=json.dumps(original, ensure_ascii=False, sort_keys=True),
        worksheet=SHEET, worksheet_row=number, feature_id=number,
        label=f"{selected['name']} · {selected['q']} mW/m²",
        workbook_sha256=WORKBOOK, source_record_url=DOI,
        role="present-day heat-flow observation",
        uncertainty_as_reported=independent["q_uncertainty"],
        units="mW/m²", quality_code=independent["Quality_Code_Child"],
        measurement_method=independent["q_method"],
    )
    return {"type": "Feature", "geometry": {"type": "Point", "coordinates": [selected["long_EW"], selected["lat_NS"]]},
            "properties": selected}

def extract_rows(companion, workbook, first, last):
    read = subprocess.check_output(
        [companion, "extract-workbook", workbook, SHEET, str(first), str(last)], timeout=90,
    )
    extract = json.loads(read)
    if (extract["format"] not in WORKBOOK_EXTRACT_FORMATS or extract["source_sha256"] != WORKBOOK
            or extract["sheet"]["name"] != SHEET or extract["reader_warnings"]):
        raise ValueError("The workbook extract failed the study source checks.")
    return extract["rows"]

def prepare(companion, workbook, text_export, output, region="scotland"):
    if digest(workbook) != WORKBOOK or digest(text_export) != TEXT_EXPORT:
        raise ValueError("The source files differ from the pinned GFZ v2026.03 editions.")
    if region == "m0027a":
        record_ids = M0027A_RECORD_IDS
        pack_id = "ihfc-m0027a-heat-flow"
        coverage = "Four published New Jersey coast and shelf measurements near Hole M0027A"
        ranges = [(25367, 25367), (25391, 25391), (30711, 30712)]
    else:
        record_ids = RECORD_IDS
        pack_id = PACK_ID
        coverage = "Three published QA points in eastern Scotland; no interpolation"
        ranges = [(5031, 5031), (37170, 37172)]
    independent = independent_rows(text_export, record_ids)
    features = []
    for first, last in ranges:
        rows = extract_rows(companion, workbook, first, last)
        features += [observation(row, independent[row["row"]], record_ids)
                     for row in rows if row["row"] in record_ids]
    if len(features) != len(record_ids):
        raise ValueError("Some publisher rows are missing.")
    from prepare_atlas import build

    output.mkdir()
    geojson = pack_id + ".geojson"
    write(output / geojson, {"type": "FeatureCollection", "features": features})
    recipe = {
        "id": pack_id, "title": "IHFC heat flow", "body": "Earth", "version": "0.1.0",
        "layers": [{
            "id": pack_id, "title": "IHFC heat flow", "kind": "points", "path": geojson,
            "source": "Global Heat Flow Data Assessment Group et al. (2024), version 2026.03, GFZ Data Services",
            "source_url": DOI, "source_product": "IHFC Global Heat Flow Database Release 2024, v2026.03",
            "license": "CC BY 4.0 · https://creativecommons.org/licenses/by/4.0/",
            "coverage": coverage,
            "scale": "Source point coordinates", "description": "Bounded publisher control",
            "default_enabled": True, "color": [250, 173, 78],
            "feature_id_field": "feature_id", "label_fields": ["label"],
        }],
    }
    write(output / (pack_id + ".recipe.json"), recipe)
    build(output, output / pack_id, recipe)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("companion", "workbook", "publisher_text_export", "new_output_directory"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--region", choices=("scotland", "m0027a"), default="scotland")
    args = parser.parse_args()
    prepare(args.companion.resolve(), args.workbook, args.publisher_text_export, args.new_output_directory, args.region)
