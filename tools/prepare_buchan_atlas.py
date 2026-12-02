#!/usr/bin/env python3
"""Prepare cited Buchan sample assays and monazite dates from the pinned supplement."""

import argparse
from collections import Counter
from contextlib import closing
import hashlib
import json
from pathlib import Path
import re
import tempfile

from openpyxl import load_workbook
from openpyxl.utils import get_column_letter
from pyproj import CRS, __proj_version__, datadir, network
from pyproj.transformer import TransformerGroup

from prepare_atlas import build


PAPER = "https://doi.org/10.1144/jgs2021-040"
SUPPLEMENT = "https://doi.org/10.6084/m9.figshare.16515396.v1"
METHODS = "https://doi.org/10.6084/m9.figshare.16515378.v1"
CITATION = "Pattison and Goldsmith (2022), Journal of the Geological Society, 179, jgs2021-040"
LICENSE = "CC BY 4.0 · Pattison and Goldsmith, Tables S1–S13 · https://creativecommons.org/licenses/by/4.0/"
TABLE_HASH = "b5771a356ea6a56ab64ef3bf0afe648229ad4a2afd6090b0fdc2c6a94f474acb"
GRID_NAME = "uk_os_OSTN15_NTv2_OSGBtoETRS.tif"
GRID_HASH = "5d6ed64d2119952c4c559fa1fccbc594b6520fc3ec3ef2fc10be13202c4384fa"
SYSTEMS = (
    ("206pb-238u", "²⁰⁶Pb/²³⁸U", 10, 18, [255, 201, 126]),
    ("207pb-235u", "²⁰⁷Pb/²³⁵U", 8, 16, [151, 183, 149]),
    ("207pb-206pb", "²⁰⁷Pb/²⁰⁶Pb", 6, 14, [132, 177, 226]),
)
OXIDES = ("SiO2", "TiO2", "Al2O3", "Fe2O3_total", "MnO", "MgO", "CaO", "Na2O", "K2O")
ASSAY_SPECIMENS = {"02-Bar-4", "02-Bu-5B", "02-Bu-6B", "07-Bu-11", "43943", "43945", "07-Bu-13"}


def expect_digest(path, digest):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError(f"Published input checksum differs for {path}.")


def cell_center(grid_reference):
    # The 100 km tiles needed by the pinned workbook.
    bases = {"NJ": (300_000, 800_000), "NK": (400_000, 800_000)}
    if not re.fullmatch(r"(NJ|NK)[0-9]{6}", grid_reference):
        raise ValueError(f"Expected a 100 m British National Grid reference, got {grid_reference}.")
    easting, northing = bases[grid_reference[:2]]
    return easting + int(grid_reference[2:5]) * 100 + 50, northing + int(grid_reference[5:]) * 100 + 50


def projection(grid):
    expect_digest(grid, GRID_HASH)
    datadir.append_data_dir(str(grid.parent))
    network.set_network_enabled(False)
    group = TransformerGroup(CRS.from_epsg(27700), CRS.from_epsg(4258), always_xy=True, allow_ballpark=False)
    if not group.best_available or GRID_NAME not in group.transformers[0].definition:
        raise ValueError("British National Grid conversion needs the pinned OSTN15 grid.")
    return group.transformers[0]


def feature(location, properties):
    return {"type": "Feature", "geometry": {"type": "Point", "coordinates": location},
            "properties": properties}


def specimen_rows(workbook):
    matches = {}
    sheet = workbook["S1 Mineral assemblages"]
    for index, row in enumerate(sheet.values, 1):
        if row[18] != "x" and str(row[1]).strip() not in ASSAY_SPECIMENS:
            continue
        sample, locality, grid_reference, zone = (str(value).strip() for value in row[1:5])
        flags = {key: value for key, value in zip(
            ("Ms", "Chl", "Bt", "Crd", "And", "St", "Grt", "Sil", "Kfs", "migm", "Ky", "Other"),
            row[5:17], strict=True,
        ) if value is not None}
        matches[sample.casefold()] = {
            "sample_id": sample, "locality": locality, "grid_reference": grid_reference,
            "zone_reported": zone, "assemblage_source_flags": json.dumps(flags, ensure_ascii=False),
            "location_source_row": index, "location_grid_resolution_m": 100,
        }
    return matches


def read_features(workbook, transform):
    specimens = specimen_rows(workbook)
    locations = {}
    for key, sample in specimens.items():
        center = cell_center(sample["grid_reference"])
        longitude, latitude = transform.transform(*center, errcheck=True)
        locations[key] = [round(longitude, 7), round(latitude, 7)]
        sample.update(grid_cell_center_easting_m=center[0], grid_cell_center_northing_m=center[1],
                      coordinate_preparation=f"OSTN15 via PROJ {__proj_version__}, 100 m cell center")
    dates = {system: [] for system, *_ in SYSTEMS}
    counts = Counter()
    for row_number, row in enumerate(workbook["S13 Monazite - isotopic"].values, 1):
        if not isinstance(row[17], (int, float)):
            continue
        key = str(row[1]).strip().casefold()
        sample = specimens[key]
        counts[key] += 1
        attributes = {
            **sample, "feature_id": row_number, "worksheet_row": row_number, "sample_id_reported": row[1],
            "grain": str(row[2]), "analysis_id": f"Grain {row[2]}",
            "citation": CITATION, "citation_url": PAPER, "archive_url": SUPPLEMENT,
            "method": "LA-ICP-MS U–Pb", "material": "Monazite", "display_age_decimals": 0,
            "pb206_counts_per_second": row[3], "pb204_counts_per_second": row[4],
            "error_correlation_206pb238u_207pb235u": row[11], "discordance_pct_as_reported": row[19],
            "interpretation": "Single-analysis apparent date. The authors interpret age populations using concordia regressions.",
        }
        for system, _, ratio, age, _ in SYSTEMS:
            attributes.update({
                f"{system}_ratio": row[ratio - 1], f"{system}_ratio_2sigma": row[ratio],
                f"{system}_age_ma": row[age - 1], f"{system}_age_2sigma_ma": row[age],
            })
        for system, isotope, _, age, _ in SYSTEMS:
            point = {**attributes, "age_ma": row[age - 1], "uncertainty_2sigma_ma": row[age],
                     "isotope_system": isotope,
                     "method": f"LA-ICP-MS · {isotope}",
                     "label": f"{sample['sample_id']} · grain {row[2]} · {row[age - 1]:.0f} Ma"}
            dates[system].append(feature(locations[key], point))
    if sum(counts.values()) != 91 or len(counts) != 9:
        raise ValueError(f"Unexpected monazite grain join: {counts}.")

    assays = []
    data = list(workbook["S3 Whole rock"].values)
    for column, name in enumerate(data[2], 1):
        key = str(name).strip().casefold()
        if str(name).strip() not in ASSAY_SPECIMENS:
            continue
        sample = specimens[key]
        values = {oxide: data[row][column - 1] for oxide, row in zip(OXIDES, range(3, 12), strict=True)}
        measured_ferrous = data[16][column - 1]
        sulfur = data[17][column - 1]
        assay = {
            "format": "mantlume-assay/1", "sample_id": sample["sample_id"],
            "source": f"{CITATION}, Table S3, {SUPPLEMENT}. Analysis methods, {METHODS}",
            "analysis_method": (
                "XRF whole rock and separately determined ferrous Fe (Hudson 1975, Supplementary Document S1 §1.1)"
                if isinstance(measured_ferrous, (int, float)) else "Fused-bead X-ray fluorescence (XRF)"
            ),
            "uncertainty": {"status": "The table gives no per-oxide errors for these assays."},
            "measurements": {
                "kind": "whole-rock-oxides", "units": "wt_percent", "values": values,
                "excluded_wt_percent": {"P2O5": data[12][column - 1], "LOI": data[13][column - 1]},
            },
        }
        properties = {
            **sample, "feature_id": column, "assay_source_column": get_column_letter(column),
            "label": f"{sample['sample_id']} · {sample['locality']}", "citation_url": PAPER,
            "source_reported_total_wt_percent": data[14][column - 1],
            "reported_total_iron_as_feo_wt_percent": data[15][column - 1],
            "measured_feo_wt_percent": None if measured_ferrous == "n/a" else measured_ferrous,
            "reported_s_wt_percent": None if sulfur == "n/a" else sulfur,
            "assay": json.dumps(assay, ensure_ascii=False),
        }
        assays.append(feature(locations[key], properties))
    if {item["properties"]["sample_id"] for item in assays} != ASSAY_SPECIMENS:
        raise ValueError("The whole-rock specimen join differs from Table S3.")
    return dates, assays


def layer(identifier, title, color, coverage, description, **options):
    return {
        "id": identifier, "title": title, "kind": "points", "path": identifier + ".geojson",
        "source": CITATION, "source_url": PAPER,
        "source_product": f"{SUPPLEMENT} · SHA-256 {TABLE_HASH}",
        "source_crs": "British National Grid (EPSG:27700) transformed with OSTN15 to geographic ETRS89 (EPSG:4258)",
        "license": LICENSE, "coverage": coverage, "scale": "100 m source grid references",
        "description": description, "feature_id_field": "feature_id", "label_fields": ["label"],
        "code_fields": ["sample_id"], "color": color, **options,
    }


def prepare(workbook_path, grid_path, output):
    expect_digest(workbook_path, TABLE_HASH)
    transform = projection(grid_path)
    with closing(load_workbook(workbook_path, read_only=True, data_only=True)) as workbook:
        dates, assays = read_features(workbook, transform)
    configuration = {"id": "earth-uk-buchan-observations", "title": "Scotland · Buchan metamorphic specimens",
                     "version": "1.0.0", "body": "Earth", "layers": []}
    for system, isotope, _, _, color in SYSTEMS:
        configuration["layers"].append(layer(
            system, f"Monazite · {isotope} apparent ages", color, "91 analyses at nine specimen locations",
            "Table S13 ratios, apparent ages in Ma, 2σ error and discordance. Original specimen context from Table S1.",
            record_schema="mantlume-geochronology/1", default_enabled=system == "206pb-238u",
        ))
    configuration["layers"].append(layer(
        "whole-rock", "Buchan whole-rock XRF", [239, 158, 127], "Four dated coastal specimens and three west Buchan assays",
        "Original XRF major oxides from Table S3, specimen locations and observed assemblage flags from Table S1.",
        record_schema="mantlume-assay/1", assay_field="assay", default_enabled=True,
    ))
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="palikoi-buchan-", dir=output.parent) as temporary:
        stage = Path(temporary)
        datasets = {**dates, "whole-rock": assays}
        for identifier, features in datasets.items():
            (stage / f"{identifier}.geojson").write_text(
                json.dumps({"type": "FeatureCollection", "features": features}, ensure_ascii=False, allow_nan=False),
                encoding="utf-8",
            )
        build(stage, stage / "pack", configuration)
        if output.exists():
            raise FileExistsError(output)
        (stage / "pack").rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tables", type=Path)
    parser.add_argument("ostn15_grid", type=Path)
    parser.add_argument("pack", type=Path)
    args = parser.parse_args()
    prepare(args.tables, args.ostn15_grid, args.pack)
