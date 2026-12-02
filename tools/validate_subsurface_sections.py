#!/usr/bin/env python3
"""Compare the IODP 313 section with the six archived publisher tables."""

import csv
from decimal import Decimal
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
LAYER = "borehole-logs"
PACK = "earth-iodp313-new-jersey"
ENDPOINTS = ("39.634101", "-73.621691", "39.519508", "-73.413208", "1000")
CONTROLS = (
    ("313-M0027A", "753971", "761245", 224, 32, 23, 631.01),
    ("313-M0028A", "753972", "757360", 171, 25, 15, 668.66),
    ("313-M0029A", "753973", "761248", 217, 30, 15, 754.55),
)
ARGUMENTS = {key: float(value) for key, value in zip(
    ("start_latitude", "start_longitude", "end_latitude", "end_longitude", "max_offset_m"),
    ENDPOINTS, strict=True,
)}


def archive(dataset):
    data = (ROOT / "assets/iodp313" / f"{dataset}.tab").read_bytes()
    lines = data.decode().split("*/\n", 1)[1].splitlines()
    headers, *rows = [line.split("\t") for line in lines]
    return hashlib.sha256(data).hexdigest(), headers, rows


def angular(a, b):
    lat1, lon1 = map(math.radians, a)
    lat2, lon2 = map(math.radians, b)
    dlon = lon2 - lon1
    length = 2 * math.asin(math.sqrt(math.sin((lat2 - lat1) / 2) ** 2
                          + math.cos(lat1) * math.cos(lat2) * math.sin(dlon / 2) ** 2))
    bearing = math.atan2(math.sin(dlon) * math.cos(lat2),
                         math.cos(lat1) * math.sin(lat2)
                         - math.sin(lat1) * math.cos(lat2) * math.cos(dlon))
    return length, bearing


def verify(binary, output):
    pack = output / PACK
    subprocess.run([binary, "atlas", "install-iodp313", pack], check=True, capture_output=True)

    def section(endpoints, *args):
        return subprocess.check_output([binary, "atlas", "subsurface", pack, LAYER, *endpoints, *args])

    report = json.loads(section(ENDPOINTS))
    assert len(report["columns"]) == 3 and report["earth_radius_m"] == 6_371_000
    assert report["source"]["manifest_sha256"] == hashlib.sha256((pack / "manifest.json").read_bytes()).hexdigest()
    start, end = (tuple(map(float, ENDPOINTS[i:i+2])) for i in (0, 2))
    length, bearing = angular(start, end)
    radius = 6_371_000
    assert abs(length * radius - report["distance_m"]) < 1e-6
    csv_path = output / "subsurface-section.csv"
    section(ENDPOINTS, csv_path)
    with csv_path.open(encoding="utf-8", newline="") as file:
        rows = list(csv.DictReader(file))
    assert len(rows) == 699 and all(None not in row and None not in row.values() for row in rows)
    for col, (hole, cores, picks, core_count, pick_count, plotted, penetration) in zip(
            report["columns"], CONTROLS, strict=True):
        assert col["borehole_id"] == hole and col["penetration_m"] == penetration
        lat_lon = (col["coordinate"]["latitude"], col["coordinate"]["longitude_east"])
        angle, to_hole = angular(start, lat_lon)
        along = math.atan2(math.sin(angle) * math.cos(to_hole - bearing), math.cos(angle))
        across = math.asin(math.sin(angle) * math.sin(to_hole - bearing))
        assert abs(along * radius - col["distance_m"]) < 1e-6
        assert abs(across * radius - col["cross_track_m"]) < 1e-6
        for dataset, source, count, kind in [
            (cores, col["core_source"], core_count, "observed_core_run"),
            (picks, col["boundary_source"], pick_count, "interpreted_boundary"),
        ]:
            digest, columns, original = archive(dataset)
            matching = [row for row in rows if row["borehole_id"] == hole and row["record_kind"] == kind]
            assert source["sha256"] == digest and source["headers"] == columns and source["rows"] == original
            assert len(matching) == len(original) == count
            for index, (exported, raw) in enumerate(zip(matching, original, strict=True), 1):
                assert (int(exported["source_data_row"]) == index and exported["source_sha256"] == digest
                        and json.loads(exported["original_row_json"]) == raw)
        for run, raw in zip(col["core_runs"], col["core_source"]["rows"], strict=True):
            assert run["top_m"] == float(raw[1]) and run["bottom_m"] == float(Decimal(raw[1]) + Decimal(raw[2]))
            assert run["recovered_m"] == float(raw[4]) and run["recovery_pct"] == float(raw[5])
        actual = col["boundary_source"]["headers"].index("Depth comm (Actual depth (mbsf))")
        for pick, raw in zip(col["boundary_picks"], col["boundary_source"]["rows"], strict=True):
            cell = raw[actual]
            expected = float(cell) if re.fullmatch(r"[0-9]+(?:\.[0-9]+)?", cell) else None
            assert pick["reported_depth_text"] == cell and pick["plotted_depth_m"] == expected
        assert sum(pick["plotted_depth_m"] is not None for pick in col["boundary_picks"]) == plotted
    assert [col["borehole_id"] for col in json.loads(section((*ENDPOINTS[:4], "4")))["columns"]] == [
        "313-M0027A", "313-M0029A"]
    reverse = json.loads(section((*ENDPOINTS[2:4], *ENDPOINTS[:2], ENDPOINTS[4])))
    for forward, back in zip(report["columns"], reversed(reverse["columns"]), strict=True):
        assert forward["borehole_id"] == back["borehole_id"]
        assert abs(forward["distance_m"] + back["distance_m"] - report["distance_m"]) < 1e-6
        assert abs(forward["cross_track_m"] + back["cross_track_m"]) < 1e-6
    summary = {"core_rows": 612, "boundary_rows": 87, "plotted_boundaries": 53,
               "distance_m": report["distance_m"], "boreholes": len(report["columns"])}
    return pack, report, summary
