#!/usr/bin/env python3
"""Build one selectable atlas layer per cited study in a screened age table."""

import argparse
from collections import defaultdict
import csv
import json
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("palikoi", type=Path)
    parser.add_argument("screened_table", type=Path)
    parser.add_argument("review_report", type=Path)
    parser.add_argument("pack", type=Path)
    parser.add_argument("--version", default="1.0.0")
    args = parser.parse_args()
    if args.pack.exists():
        raise FileExistsError(args.pack)
    sources = json.loads(args.review_report.read_text(encoding="utf-8"))["data_verification"]
    papers = {paper["reference_id"]: paper for paper in sources["matches"]}
    groups = defaultdict(list)
    with args.screened_table.open(encoding="utf-8", newline="") as file:
        reader = csv.DictReader(file)
        headers = reader.fieldnames
        for row in reader:
            key = row["bibliography_reference_id"]
            if key not in papers or row["citation_url"] != papers[key]["doi"]:
                raise ValueError(f"Mismatch with the literature review for {key}.")
            groups[key].append(row)
    layers = []
    with tempfile.TemporaryDirectory(prefix="palikoi-literature-", dir=args.pack.parent) as temp:
        root = Path(temp)
        output = root / "pack"
        output.mkdir()
        for key, rows in sorted(groups.items()):
            paper = papers[key]
            if len(rows) != paper["date_records"]:
                raise ValueError(f"Unexpected date count for {key}.")
            layer_id = key.lower()
            table = root / f"{key}.csv"
            with table.open("w", encoding="utf-8", newline="") as file:
                writer = csv.DictWriter(file, fieldnames=headers)
                writer.writeheader()
                writer.writerows(rows)
            stage = root / layer_id
            subprocess.run(
                [args.palikoi.resolve(), "atlas", "import-ages", table, stage, layer_id],
                check=True, stdout=subprocess.DEVNULL,
            )
            layer = json.loads((stage / "manifest.json").read_text(encoding="utf-8"))["layers"][0]
            name = layer_id + ".mlv"
            (stage / layer["file"]).rename(output / name)
            layer.update(
                id=layer_id,
                file=name,
                title=paper["title"],
                source=paper["citation"],
                source_url=paper["doi"],
                source_product=f"Wu, Fang and Ji v2.1 · {key} · {layer['source_product']}",
                source_crs="Publisher-transcribed GPS degrees, datum unreported; displayed as WGS84",
                license=f"{sources['archive_license']} · {sources['archive']}",
                scale=f"{len(rows):,} isotope dates · Ma",
                default_enabled=key in {"REF-00206", "REF-00648", "REF-03920", "REF-04798"},
            )
            layers.append(layer)
        manifest = {
            "id": "earth-literature-zircon-ages",
            "title": "Published zircon ages",
            "version": args.version,
            "body": "Earth",
            "format": "mantlume-atlas/1",
            "coordinates": "geographic-east-positive",
            "layers": layers,
        }
        (output / "manifest.json").write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8",
        )
        subprocess.run(
            [args.palikoi.resolve(), "atlas", "verify", output, "--preset", manifest["id"]],
            check=True, stdout=subprocess.DEVNULL,
        )
        output.rename(args.pack)
    print(f"Verified {sum(len(rows) for rows in groups.values()):,} ages across {len(layers)} layers.")


if __name__ == "__main__":
    main()
