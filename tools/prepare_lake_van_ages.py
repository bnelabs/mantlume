#!/usr/bin/env python3
"""Extract specimen positions and K–Ar dating results from the Lake Van erratum."""

import argparse
import hashlib
import json
import re
from pathlib import Path

import pymupdf


SOURCE = "https://doi.org/10.1134/S1028334X10110309"
SOURCE_SHA256 = "48928c61c2970ed21b3531c9c9efe72fcff432a5763fba74c87b9cf109b26bfe"
DECIMAL = r"[0-9]+\.[0-9]+"
ROW = re.compile(
    rf"^\s*(\d\d)[\s-]+(\d{{1,3}})\s+({DECIMAL}),\s+({DECIMAL})\s+(.+?)\s+"
    rf"({DECIMAL})\s+±\s+({DECIMAL})\s+({DECIMAL})\s+±\s+({DECIMAL})\s+"
    rf"({DECIMAL})\s+±\s+({DECIMAL})\s*$"
)


def records(path):
    if hashlib.sha256(path.read_bytes()).hexdigest() != SOURCE_SHA256:
        raise ValueError("Use the pinned 2010 corrected publisher PDF.")
    features = []
    with pymupdf.open(path) as pdf:
        for index, expected in ((2, 34), (3, 11)):
            previous_rock = None
            count = 0
            for line in pdf[index].get_text(sort=True).splitlines():
                match = ROW.fullmatch(line)
                if match is None:
                    continue
                year, number, lat, lon, rock, potassium, potassium_error, argon, argon_error, age, error = match.groups()
                sample = f"{year}-{number}"
                if rock == "“":
                    if previous_rock is None:
                        raise ValueError(f"No rock type to carry forward for {sample}.")
                    rock = previous_rock
                previous_rock = rock
                latitude, longitude = float(lat), float(lon)
                if not (38.8 < latitude < 39.2 and 43.3 < longitude < 43.8):
                    raise ValueError(f"Unexpected coordinates for Lake Van sample {sample}.")
                features.append({
                    "type": "Feature",
                    "geometry": {"type": "Point", "coordinates": [longitude, latitude]},
                    "properties": {
                        "feature_id": int(year) * 1000 + int(number),
                        "sample_id": sample,
                        "label": f"{sample} · {rock}",
                        "rock": rock,
                        "method": "K–Ar",
                        "material": "Rock groundmass",
                        "age_ma": float(age),
                        "uncertainty_2sigma_ma": float(error),
                        "age_reported_ma": age,
                        "uncertainty_2sigma_reported_ma": error,
                        "potassium_percent": float(potassium),
                        "potassium_uncertainty_1sigma_percent": float(potassium_error),
                        "radiogenic_argon_40_ng_per_g": float(argon),
                        "radiogenic_argon_40_uncertainty_1sigma_ng_per_g": float(argon_error),
                        "latitude_north": latitude,
                        "longitude_east": longitude,
                        "source_page": 1548 + index,
                        "source_url": SOURCE,
                    },
                })
                count += 1
            if count != expected:
                raise ValueError(f"Expected {expected} dating rows on page {1548 + index}, found {count}.")
    if len({item["properties"]["feature_id"] for item in features}) != len(features):
        raise ValueError("Repeated Lake Van sample ID.")
    return {"type": "FeatureCollection", "features": features}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("erratum_pdf", type=Path)
    parser.add_argument("output_geojson", type=Path)
    args = parser.parse_args()
    args.output_geojson.write_text(
        json.dumps(records(args.erratum_pdf), ensure_ascii=False, indent=2, allow_nan=False) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
