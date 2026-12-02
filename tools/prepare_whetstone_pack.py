#!/usr/bin/env python3
"""Build the Ontario Grenville pack from the pinned CGMC GeoPackage and field fixture."""

import argparse
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from prepare_atlas import build


ROOT = Path(__file__).resolve().parents[1]
GPKG_SHA256 = "a19f630f818984097567c2584cb007668e377c30ae15f1a8f1e2548df72a512a"


def assays(fixture):
    features = []
    for index, (alias, specimen) in enumerate(fixture["specimens"].items(), start=1):
        location = specimen["location"]
        weights = specimen["whole_rock_wt_percent"]
        excluded = {key: weights[key] for key in ("P2O5", "LOI")}
        identifier = specimen["field_id"]
        assay = {
            "format": "mantlume-assay/1",
            "sample_id": identifier,
            "name": f"Whetstone Lake {alias}",
            "analytical_row_id": specimen["assay_row"],
            "analysis_method": "Whole-rock XRF and FeO titration, Activation Laboratories",
            "source": f"Forshaw (2021), Table B.4, {specimen['assay_row']}. Alias and collection position from Tables B.1 and B.2. {fixture['sources']['thesis_handle']}",
            "uncertainty": {"status": "unreported in Table B.4", "oxide_wt_percent": None},
            "measurements": {
                "kind": "whole-rock-oxides",
                "units": "wt_percent",
                "values": {key: value for key, value in weights.items() if key not in excluded},
                "excluded_wt_percent": excluded,
                "iron_basis": "Separate FeO by titration and Fe2O3 calculated from total iron",
            },
            "source_location": {
                **location, "crs": "EPSG:26918", "datum": "NAD83", "positional_uncertainty_m": None,
            },
        }
        features.append({
            "type": "Feature",
            "properties": {"feature_id": index, "sample_id": identifier, "title": f"{alias} · {identifier}", "assay": assay},
            "geometry": {"type": "Point", "coordinates": [location["utm_easting_m"], location["utm_northing_m"]]},
        })
    return {"type": "FeatureCollection", "crs": {"type": "name", "properties": {"name": "EPSG:26918"}}, "features": features}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("geopackage", type=Path, help="gpkg/cgmc.gpkg from GSC Open File 9169")
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    with args.geopackage.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != GPKG_SHA256:
            raise SystemExit("The GeoPackage differs from the pinned Open File 9169 source.")
    recipe = json.loads((ROOT / "tools/recipes/ontario-grenville.json").read_text(encoding="utf-8"))
    fixture = json.loads((ROOT / "tests/fixtures/whetstone-lake-egad071.json").read_text(encoding="utf-8"))
    args.destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=args.destination.parent, prefix="mantlume-whetstone-source-") as temporary:
        base = Path(temporary)
        (base / "cgmc.gpkg").symlink_to(args.geopackage.resolve(strict=True))
        (base / "whetstone-assays.geojson").write_text(json.dumps(assays(fixture), ensure_ascii=False), encoding="utf-8")
        build(base, args.destination, recipe)


if __name__ == "__main__":
    main()
