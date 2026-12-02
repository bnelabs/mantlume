#!/usr/bin/env python3
"""Join a frozen literature screen to the Wu et al. zircon v2.1 workbooks."""

import argparse
from collections import Counter
import csv
import hashlib
import json
import math
from pathlib import Path
import re
import xml.etree.ElementTree as ET
from zipfile import ZipFile


ARCHIVE = "https://doi.org/10.5281/zenodo.8303076"
METHODS = "https://doi.org/10.5194/essd-15-5171-2023"
PUBLISHED_HASHES = {
    "References_v2.1.xlsx": "64f1ec1f997ea1a449a252064144c46c",
    "Database_v2.1_part1.xlsx": "6be0fa9856cbfdb382bf66fd49e241ac",
    "Database_v2.1_part2.xlsx": "cedba27049636d92bc9c4ab0611e7881",
    "Database_v2.1_part3.xlsx": "50b2d9c9616cfdec7368279af39fd575",
}
ISOTOPES = ("206Pb/238U", "207Pb/235U", "207Pb/206Pb", "208Pb/232Th")
FIELDS = [
    "sample_id", "latitude", "longitude", "age", "age_unit", "uncertainty",
    "uncertainty_basis", "method", "material", "citation", "citation_url",
    "archive_url", "archive_methods", "archive_license", "archive_file",
    "archive_row", "chronological_record_id", "original_sample_id",
    "bibliography_reference_id", "date_system", "date_interpretation",
    "coordinate_provenance", "instrument_group", "reference_material", "host_lithology",
] + [f"{quantity}{isotope}{suffix}" for isotope in ISOTOPES
     for quantity in ("isotope", "age") for suffix in ("", "_σ")]
XLSX = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
COLUMN_NAME = re.compile(r"^[A-Z]+")


def workbook_rows(path, wanted=None):
    with ZipFile(path) as workbook:
        with workbook.open("xl/sharedStrings.xml") as shared:
            strings = ["".join(item.itertext()) for item in ET.parse(shared).getroot()]
        with workbook.open("xl/worksheets/sheet1.xml") as sheet:
            contents = None
            for event, element in ET.iterparse(sheet, events=("start", "end")):
                if event == "start" and element.tag == XLSX + "sheetData":
                    contents = element
                if event != "end" or element.tag != XLSX + "row":
                    continue
                def value(cell):
                    text = cell.findtext(XLSX + "v", "")
                    return strings[int(text)] if text and cell.get("t") == "s" else text
                if len(element) and (wanted is None or value(element[0]) in wanted):
                    yield element.get("r"), {
                        COLUMN_NAME.match(cell.get("r")).group(): value(cell)
                        for cell in element
                    }
                contents.remove(element)


def doi(text):
    start = text.lower().find("10.")
    return text[start:].strip().rstrip(".").lower() if start >= 0 else ""


def decimal(text):
    try:
        value = float(text)
        return value if math.isfinite(value) else None
    except ValueError:
        return None


def observations(path, references, counters):
    headers = next(values for _, values in workbook_rows(path) if values.get("A") == "Ref_number")
    for row, cells in workbook_rows(path, references):
        values = {name: cells.get(column, "") for column, name in headers.items()}
        ident = values["Ref_number"]
        counters[ident]["database_rows"] += 1
        latitude, longitude = (decimal(values[field]) for field in ("Latitude", "Longitude"))
        if (latitude is None or longitude is None
                or not (-90 <= latitude <= 90 and -180 <= longitude <= 180)):
            continue
        counters[ident]["located_rows"] += 1
        reference = references[ident]
        record_id = values["Data_number"]
        sample = values["Sample_number"] or "Sample ID unreported"
        instrument = values["Instrument"] or "Instrument unreported"
        for isotope in ISOTOPES:
            age_text = values["age" + isotope]
            age = decimal(age_text)
            if age is None or not 0 < age <= 4567:
                continue
            error_text = values[f"age{isotope}_σ"]
            error = decimal(error_text)
            has_error = error is not None and 0 <= error <= (4567 / 2)
            counters[ident]["date_records"] += 1
            yield {
                "sample_id": f"{sample} · {isotope} · #{record_id}",
                "latitude": values["Latitude"],
                "longitude": values["Longitude"],
                "age": age_text,
                "age_unit": "Ma",
                "uncertainty": error_text if has_error else "",
                "uncertainty_basis": "1sigma" if has_error else "",
                "method": f"{isotope} date · {instrument}",
                "material": "Zircon",
                "citation": reference["citation"],
                "citation_url": reference["doi"],
                "archive_url": ARCHIVE,
                "archive_methods": METHODS,
                "archive_license": "CC BY 4.0",
                "archive_file": path.name,
                "archive_row": row,
                "chronological_record_id": record_id,
                "original_sample_id": values["Sample_number"],
                "bibliography_reference_id": ident,
                "date_system": isotope,
                "date_interpretation": "Published isotope-specific date. Interpret the age using the paper and concordance evidence.",
                "coordinate_provenance": "Geographic GPS coordinates transcribed by Wu et al. Per-record horizontal accuracy and datum are unreported.",
                "instrument_group": values["Instrument"],
                "reference_material": values["Reference_material"],
                "host_lithology": values["Lithology"],
                **{key: val for key, val in values.items() if key in FIELDS},
            }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive_folder", type=Path)
    parser.add_argument("literature_screen", type=Path)
    parser.add_argument("table", type=Path)
    parser.add_argument("review_report", type=Path)
    args = parser.parse_args()
    for name, expected in PUBLISHED_HASHES.items():
        with (args.archive_folder / name).open("rb") as file:
            actual = hashlib.file_digest(file, "md5").hexdigest()
        if actual != expected:
            raise ValueError(f"{name} differs from the Zenodo version 2.1 checksum.")

    review = json.loads(args.literature_screen.read_text(encoding="utf-8"))
    eligible = {doi(paper["doi"]) for author in review["authors"] for paper in author["papers"]}
    refs = {}
    for _, record in workbook_rows(args.archive_folder / "References_v2.1.xlsx"):
        identifier = doi(record.get("K", ""))
        if identifier not in eligible:
            continue
        pages = "–".join([record.get("I", ""), record.get("J", "")]).strip("–")
        refs[record["A"]] = {
            "doi": f"https://doi.org/{identifier}",
            "title": record["E"],
            "citation": (
                f"{record['B']}, {record['C']} (first author, {record['D']}). "
                f"{record['E']}. {record.get('F', '')} {record.get('G', '')}, {pages}."
            ),
        }
    counters = {key: Counter() for key in refs}
    with args.table.open("w", encoding="utf-8", newline="") as file:
        table = csv.DictWriter(file, fieldnames=FIELDS)
        table.writeheader()
        for path in sorted(args.archive_folder.glob("Database_v2.1_part*.xlsx")):
            print(f"Scanning {path.name}", flush=True)
            for record in observations(path, refs, counters):
                table.writerow(record)
    review["data_verification"] = {
        "archive": ARCHIVE,
        "archive_article": METHODS,
        "archive_license": "CC BY 4.0",
        "reference_join": "Exact DOI match to References_v2.1.xlsx, then Ref_number in the observation workbooks.",
        "inclusion": "Require both geographic coordinates and an isotope-specific date in the supported Earth age range. Preserve source ratios and reported uncertainty.",
        "matches": [dict(reference_id=key, **reference, **counters[key])
                    for key, reference in refs.items()],
    }
    args.review_report.write_text(json.dumps(review, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("Joined", len(refs), "references;", sum(c["date_records"] for c in counters.values()),
          "individual isotope-specific dates.", flush=True)


if __name__ == "__main__":
    main()
