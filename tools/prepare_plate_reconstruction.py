#!/usr/bin/env python3
"""Prepare the version-pinned EarthByte reconstruction for offline use."""

import argparse
import bisect
import collections
import csv
import hashlib
import json
import math
from pathlib import Path
import shutil
import tempfile
import zipfile

import pygplates


PACK_ID = "earth-zahirovic-2022"
DATA_URL = "https://doi.org/10.5281/zenodo.14188878"
PAPER_URL = "https://doi.org/10.1002/gdj3.146"
ARCHIVE_SHA256 = "a7dafd1c2ca46926bea5a31e58c3f6cad53692744738eedfd9fcf2a1bde31f9e"
REFERENCER = "PyGPlates 1.0.0"
ROOT = "Zahirovic_etal_2022_GDJ"
ROTATION = "CombinedRotations.rot"
GEOMETRIES = (
    "Feature_Geometries.gpml",
    "Plate_Boundaries.gpml",
    "Deforming_Networks_Active.gpml",
    "Deforming_Networks_Inactive.gpml",
)
MAX_AGE = 410
ANCHOR = 0
AXES = tuple(pygplates.PointOnSphere(*point) for point in ((0, 0), (0, 90), (90, 0)))


def checksum(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def file_pin(path):
    return {"file": path.name, "sha256": checksum(path)}


def extract(source, directory):
    if checksum(source) != ARCHIVE_SHA256:
        raise ValueError(f"Input must match {DATA_URL}, PlateMotionModel_and_GeometryFiles.zip")
    files = {}
    with zipfile.ZipFile(source) as archive:
        for name in (ROTATION, *GEOMETRIES):
            member = f"{ROOT}/{name}"
            with archive.open(member) as input_file, (directory / name).open("wb") as output:
                shutil.copyfileobj(input_file, output)
            files[member] = checksum(directory / name)
    return files


def rotation_model(path):
    return pygplates.RotationModel(
        str(path),
        reconstruction_tree_cache_size=3,
        extend_total_reconstruction_poles_to_distant_past=False,
        default_anchor_plate_id=ANCHOR,
    )


def write_poles(source, target):
    sequences = collections.defaultdict(list)
    with target.open("w", encoding="utf-8", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow((
            "sequence", "moving_plate_id", "fixed_plate_id", "age_ma",
            "pole_latitude_deg", "pole_longitude_deg", "angle_deg",
        ))
        for index, feature in enumerate(pygplates.FeatureCollection(str(source)), 1):
            fixed, moving, sampling = feature.get_total_reconstruction_pole()
            ages, rotations = [], []
            for sample in sampling.get_enabled_time_samples():
                age = sample.get_time()
                rotation = sample.get_value().get_finite_rotation()
                if ages and age <= ages[-1]:
                    raise ValueError(f"Source sequence {index} has nonincreasing ages")
                ages.append(age)
                rotations.append(rotation)
                writer.writerow((index, moving, fixed, age, *rotation.get_lat_lon_euler_pole_and_angle_degrees()))
            if ages:
                sequences[moving].append((index, fixed, ages, rotations))
    return sequences


def route_events(sequences):
    """Cut at all edge windows and at the knots of competing pole sequences."""
    events = {0, MAX_AGE}
    for series in sequences.values():
        for sequence, _, ages, _ in series:
            events.update((ages[0], ages[-1]))
            for other, _, other_ages, _ in series:
                if other != sequence:
                    events.update(age for age in ages if other_ages[0] <= age <= other_ages[-1])
    return sorted(age for age in events if 0 <= age <= MAX_AGE)


def age_match(sequence, age):
    _, _, ages, rotations = sequence
    high = bisect.bisect_left(ages, age)
    if ages[high] == age:
        return rotations[high]
    return pygplates.FiniteRotation.interpolate(
        rotations[high - 1], rotations[high], ages[high - 1], ages[high], age,
    )


def same_rotation(left, right):
    return all(math.dist((left * p).to_xyz(), (right * p).to_xyz()) < 2e-10 for p in AXES)


def write_routes(model, sequences, events, target):
    # Even slots are exact cuts. Odd slots represent open intervals between cuts.
    # The Rust engine still interpolates finite poles and composes each queried path.
    active = {}
    spans = collections.defaultdict(list)
    ages = [events[0]]
    for low, high in zip(events, events[1:]):
        ages.extend(((low + high) / 2, high))
    for slot, age in enumerate(ages):
        previous, active = active, {}
        tree = model.get_reconstruction_tree(age)
        second_tree = None
        for edge in tree.get_edges():
            moving, fixed = edge.get_moving_plate_id(), edge.get_fixed_plate_id()
            candidates = [
                item for item in sequences[moving]
                if item[1] == fixed and item[2][0] <= age <= item[2][-1]
            ]
            if len(candidates) > 1:
                rotation = edge.get_relative_total_rotation()
                candidates = [item for item in candidates if same_rotation(age_match(item, age), rotation)]
            if slot % 2 and len(candidates) > 1:
                left = events[slot // 2]
                second_age = left + (age - left) * 0.61
                if second_tree is None:
                    second_tree = model.get_reconstruction_tree(second_age)
                second_edge = second_tree.get_edge(moving)
                if second_edge is None or second_edge.get_fixed_plate_id() != fixed:
                    raise ValueError(f"Unexpected topology change at {second_age} Ma for plate {moving}")
                rotation = second_edge.get_relative_total_rotation()
                candidates = [item for item in candidates if same_rotation(age_match(item, second_age), rotation)]
            if not candidates:
                raise ValueError(f"No source rotation for GPlates edge {moving} → {fixed} at {age} Ma")
            sequence = candidates[0][0]
            active[moving] = sequence
            if previous.get(moving) == sequence:
                spans[moving][-1][1] = slot
            else:
                spans[moving].append([slot, slot, sequence])
    with target.open("w", encoding="utf-8", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(("moving_plate_id", "first_slot", "last_slot", "sequence"))
        for moving, rows in sorted(spans.items()):
            writer.writerows((moving, *row) for row in rows)


def feature_fields(resolved):
    feature = resolved.get_feature()
    return {
        "feature_id": str(feature.get_feature_id()),
        "feature_type": str(feature.get_feature_type()),
        "plate_id": feature.get_reconstruction_plate_id(None),
    }


def coordinates(points):
    return [[round(lat, 7), round(lon, 7)] for lat, lon in (point.to_lat_lon() for point in points)]


def snapshot_at(features, model, age):
    return pygplates.TopologicalSnapshot(features, model, age, anchor_plate_id=ANCHOR)


def write_topology(features, model, age, target):
    snapshot = snapshot_at(features, model, age)
    polygons, segments = [], []
    for topology in snapshot.get_resolved_topologies():
        polygon = topology.get_resolved_boundary()
        polygons.append({
            **feature_fields(topology),
            "kind": "network" if isinstance(topology, pygplates.ResolvedTopologicalNetwork) else "plate",
            "rings": [coordinates(polygon.get_exterior_ring_points())] + [
                coordinates(polygon.get_interior_ring_points(index))
                for index in range(polygon.get_number_of_interior_rings())
            ],
        })
    for section in snapshot.get_resolved_topological_sections():
        source = feature_fields(section)
        for segment in section.get_shared_sub_segments():
            associations = zip(
                segment.get_sharing_resolved_topologies(),
                segment.get_sharing_resolved_topology_on_left_flags(),
                segment.get_sharing_resolved_topology_geometry_reversal_flags(),
                strict=True,
            )
            segments.append({
                **source,
                "points": coordinates(segment.get_geometry()),
                "shared_by": sorted(
                    [{"feature_id": feature_fields(t)["feature_id"], "left": left, "reversed": reversed_}
                     for t, left, reversed_ in associations],
                    key=lambda item: (item["feature_id"], item["left"], item["reversed"]),
                ),
            })
    data = {
        "format": "mantlume-plate-topology/1", "age_ma": age, "anchor_plate_id": ANCHOR,
        "polygons": sorted(polygons, key=lambda polygon: (polygon["feature_id"], polygon["rings"])),
        "segments": sorted(segments, key=lambda segment: (segment["feature_id"], segment["points"])),
    }
    target.write_text(json.dumps(data, separators=(",", ":"), allow_nan=False) + "\n", encoding="utf-8")


def prepare(archive, output):
    if str(pygplates.__version__) != "1.0.0":
        raise ValueError(f"Use {REFERENCER} for source normalization and topology resolution")
    if output.exists():
        raise ValueError(f"Choose a new output path. {output} already exists.")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="mantlume-earthbyte-", dir=output.parent) as stage:
        directory = Path(stage)
        source = directory / "source"
        source.mkdir()
        hashes = extract(archive, source)
        pack = directory / "pack"
        pack.mkdir()
        model = rotation_model(source / ROTATION)
        poles = pack / "rotations.csv"
        sequences = write_poles(source / ROTATION, poles)
        events = route_events(sequences)
        routes = pack / "rotation-routes.csv"
        write_routes(model, sequences, events, routes)
        print(f"Selected rotation routes at {len(events)} age cuts", flush=True)
        features = [pygplates.FeatureCollection(str(source / entry)) for entry in GEOMETRIES]
        snapshots = []
        for age in range(MAX_AGE + 1):
            snapshot = pack / f"topology-{age:03d}.json"
            write_topology(features, model, age, snapshot)
            snapshots.append({"age_ma": age, **file_pin(snapshot)})
            if age % 50 == 0:
                print(f"Resolved {age} Ma", flush=True)
        manifest = {
            "format": "mantlume-atlas/1",
            "id": PACK_ID,
            "title": "EarthByte global plate reconstruction",
            "version": "1.0.0",
            "body": "Earth",
            "coordinates": "geographic-east-positive",
            "layers": [],
            "plate_model": {
                "format": "mantlume-plate-model/1",
                "source": "Zahirovic et al. (2022), EarthByte global plate model, data release 3.0",
                "source_url": DATA_URL,
                "paper_url": PAPER_URL,
                "license": "CC BY 4.0",
                "license_url": "https://creativecommons.org/licenses/by/4.0/",
                "reference_engine": REFERENCER,
                "frame": "Optimized mantle reference frame, anchor plate 0",
                "anchor_plate_id": ANCHOR,
                "min_age_ma": 0,
                "max_age_ma": MAX_AGE,
                "snapshot_interval_ma": 1,
                "coordinate_decimals": 7,
                "source_archive_sha256": ARCHIVE_SHA256,
                "source_members_sha256": hashes,
                "rotation_poles": file_pin(poles),
                "rotation_routes": file_pin(routes),
                "route_events_ma": events,
                "snapshots": snapshots,
            },
        }
        (pack / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        pack.rename(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("archive", type=Path)
    cli.add_argument("output", type=Path)
    args = cli.parse_args()
    prepare(args.archive, args.output)
