#!/usr/bin/env python3
"""Compare exported sections with the source grid bytes and an independent distance calculation."""

import argparse
import csv
import hashlib
import json
import math
import struct
import subprocess
from collections import Counter
from pathlib import Path


def angle(a, b):
    latitude_a, latitude_b = map(math.radians, (a[0], b[0]))
    delta_lon = math.radians(b[1] - a[1])
    delta_lat = latitude_b - latitude_a
    h = math.sin(delta_lat / 2) ** 2 + math.cos(latitude_a) * math.cos(latitude_b) * math.sin(delta_lon / 2) ** 2
    return 2 * math.asin(min(1.0, math.sqrt(h)))


def validate(binary, output, pack, layer_id, start, finish, radius, coverage):
    manifest = pack / "manifest.json"
    layer, = (layer for layer in json.loads(manifest.read_text())["layers"] if layer["id"] == layer_id)
    grid = (pack / layer["file"]).read_bytes()
    magic, width, height = struct.unpack_from("<8sII", grid)
    assert magic == b"MTLG001\n" and len(grid) == 16 + width * height * 2
    manifest_digest = hashlib.sha256(manifest.read_bytes()).hexdigest()
    grid_digest = hashlib.sha256(grid).hexdigest()
    bounds = layer.get("bounds_east_degrees")
    scale, offset = layer.get("sample_scale", 1), layer.get("sample_offset", 0)

    count = 201
    subprocess.run([binary, "atlas", "profile", pack, layer_id, *map(str, (*start, *finish, count)), output], check=True)
    totals = Counter()
    max_distance_error = 0.0
    length = radius * angle(start, finish)
    with output.open(newline="") as f:
        rows = list(csv.DictReader(f))
    assert len(rows) == count
    for index, row in enumerate(rows):
        latitude, longitude = float(row["latitude_deg"]), float(row["longitude_east_deg"])
        distance = float(row["distance_m"])
        if index == 0:
            assert (latitude, longitude) == start
        if index == count - 1:
            assert (latitude, longitude) == finish
        assert int(row["sample_index"]) == index and float(row["horizontal_radius_m"]) == radius
        assert abs(distance - index * length / (count - 1)) < 1e-7
        max_distance_error = max(max_distance_error, abs(distance - radius * angle(start, (latitude, longitude))))
        assert abs(radius * angle((latitude, longitude), finish) - (length - distance)) < 1e-7
        assert row["vertical_datum"] == layer["datum"]
        assert row["manifest_sha256"] == manifest_digest and row["layer_sha256"] == grid_digest
        if bounds:
            west, south, east, north = bounds
            if not (south <= latitude <= north and west <= longitude <= east):
                assert row["coverage"] == "outside-grid"
                assert not row["elevation_m"] and not row["grid_row"] and not row["grid_column"]
                totals.update(["outside-grid"])
                continue
        else:
            west, south, east, north = -180, -90, 180, 90
            longitude = (longitude + 180) % 360 - 180
        column = min(width - 1, math.floor((longitude - west) / ((east - west) / width)))
        line = min(height - 1, math.floor((north - latitude) / ((north - south) / height)))
        assert (int(row["grid_row"]), int(row["grid_column"])) == (line, column)
        raw, = struct.unpack_from("<h", grid, 16 + 2 * (line * width + column))
        if raw == -32768:
            assert row["coverage"] == "no-data" and not row["elevation_m"]
        else:
            assert row["coverage"] == "observed" and float(row["elevation_m"]) == raw * scale + offset
        totals.update([row["coverage"]])

    assert max_distance_error < 1e-7, max_distance_error
    assert totals.keys() == set(coverage), totals
    return {
        "layer": layer_id,
        "source_datum": layer["datum"],
        "reference_sphere_radius_m": radius,
        "length_m": length,
        "max_distance_error_m": max_distance_error,
        "sample_coverage": dict(totals),
        "profile_sha256": hashlib.sha256(output.read_bytes()).hexdigest(),
    }


def profile_cases(earth_etopo2, moon_apollo15, mars_gale):
    return {
        "earth-etna": (earth_etopo2, "etopo2-elevation", (37.73, 14.21), (37.8, 16.12), 6_371_000, ["observed"]),
        "earth-antimeridian": (earth_etopo2, "etopo2-elevation", (-21.25, 179.12), (-21.37, -179.31), 6_371_000, ["observed"]),
        "moon-hadley-rille": (moon_apollo15, "lroc-apollo15-dtm", (25.99094, 3.27), (25.99094, 3.87), 1_737_400,
                              ["observed", "no-data", "outside-grid"]),
        "mars-bradbury": (mars_gale, "gale-bradbury-dtm", (-4.58947, 137.412), (-4.58947, 137.466), 3_389_500,
                          ["observed", "outside-grid"]),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "earth_etopo2", "moon_apollo15", "mars_gale", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    cases = profile_cases(args.earth_etopo2, args.moon_apollo15, args.mars_gale)
    report = {
        name: validate(args.binary.resolve(), args.output / (name + ".csv"), *case)
        for name, case in cases.items()
    }
    (args.output / "terrain-section-verification.json").write_text(json.dumps(report, indent=2) + "\n")
    for name, case in report.items():
        print(name, case["sample_coverage"], "maximum distance error", case["max_distance_error_m"], "m")


if __name__ == "__main__":
    main()
