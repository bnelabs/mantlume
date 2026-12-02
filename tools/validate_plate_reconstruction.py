#!/usr/bin/env python3
"""Compare Palikoi's reconstructed points and topology metrics with PyGPlates."""

import argparse
from collections import Counter
import itertools
import json
import math
import os
from pathlib import Path
import random
import shutil
import subprocess
import tempfile
import zipfile

import pygplates

from prepare_plate_reconstruction import (
    ANCHOR, ARCHIVE_SHA256, GEOMETRIES, MAX_AGE, PAPER_URL, DATA_URL, ROOT,
    ROTATION, checksum, extract, rotation_model,
)


AXES = ((0, 0), (0, 90), (90, 0))
SPHERE_RADIUS_M = 6_371_008.8
POINT_TOLERANCE_M = 0.1
AREA_TOLERANCE_SR = 2e-6
LENGTH_TOLERANCE_RAD = 2e-5
CTRL_FRAMES = {0, 10, 70, 120, 207, 300, 410}
SITES = (
    ("Cape Town", -33.925, 18.424),
    ("Sydney", -33.865, 151.209),
    ("Whetstone Lake", 40.917, -72.438),
    ("Kinnairdy", 57.49, -2.64),
)


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def cli(binary, *args):
    return json.loads(subprocess.check_output([str(binary), *map(str, args)], text=True))


def make_point(plate, age, lat, lon, label=None):
    point = {"plate_id": plate, "age_ma": age, "latitude": lat, "longitude": lon}
    if label:
        point["label"] = label
    return point


def point_cases(model, events, sites):
    randomizer = random.Random(184562)
    ages = set(events)
    ages.update((low + high) / 2 for low, high in itertools.pairwise(events))
    ages.update(low + (high - low) * 0.2718 for low, high in itertools.pairwise(events))
    ages.update((0.125, 10, 39.6, 41.25, 69.875, 70, 83, 100.5, 120, 199.5, 207, 350.25))
    for age in sorted(ages):
        tree = model.get_reconstruction_tree(age)
        connected = sorted(edge.get_moving_plate_id() for edge in tree.get_edges())
        plates = randomizer.sample(connected, min(8, len(connected)))
        for plate in plates:
            for lat, lon in AXES:
                yield make_point(plate, age, lat, lon)
        # Controls include a fixed reference and a deliberately unsupported plate.
        yield make_point(ANCHOR, age, 32, -179)
        yield make_point(9_000_001, age, -17, 178)
        for label, lat, lon, plate in sites:
            yield make_point(plate, age, lat, lon, label if age in (0, 10, 70, 120, 207, 410) else None)


def compare_points(binary, pack, work, model, events, sites):
    cases = iter(point_cases(model, events, sites))
    maximum = 0
    transformed = unresolved = compared_chains = 0
    site_rows = []
    request = work / "request.json"
    while batch := list(itertools.islice(cases, 2400)):
        request.write_text(json.dumps({"format": "mantlume-plate-point-request/1", "points": batch}))
        actual = cli(binary, "atlas", "reconstruct", pack, request)
        require(len(actual["points"]) == len(batch), "Reconstruction lost point requests")
        require(actual["model"]["source_archive_sha256"] == ARCHIVE_SHA256, "Source archive pin differs")
        for point, result in zip(batch, actual["points"], strict=True):
            age, plate = point["age_ma"], point["plate_id"]
            context = f"plate {plate}, {age} Ma, {point['latitude']}/{point['longitude']}"
            require(point == result["input"], f"Original coordinate or metadata changed at {context}")
            expected = model.get_rotation(age, plate, anchor_plate_id=ANCHOR,
                                          use_identity_for_missing_plate_ids=False)
            if expected is None:
                require(result["status"] == "no_rotation_path" and result["reconstructed"] is None, context)
                unresolved += 1
                continue
            require(result["status"] == "reconstructed", context)
            want = expected * pygplates.PointOnSphere(point["latitude"], point["longitude"])
            coordinate = result["reconstructed"]
            got = pygplates.PointOnSphere(coordinate["latitude"], coordinate["longitude"])
            distance = 2 * math.asin(min(1, math.dist(got.to_xyz(), want.to_xyz()) / 2)) * SPHERE_RADIUS_M
            require(distance <= POINT_TOLERANCE_M, f"{context}: {distance:.6g} m")
            maximum = max(maximum, distance)
            transformed += 1
            if plate != ANCHOR:
                edge = model.get_reconstruction_tree(age).get_edge(plate)
                for link in result["plate_chain"]:
                    require(edge is not None and edge.get_moving_plate_id() == link["moving_plate_id"]
                            and edge.get_fixed_plate_id() == link["fixed_plate_id"]
                            and link["younger_pole_ma"] <= age <= link["older_pole_ma"],
                            f"Rotation chain differs at {context}")
                    edge = edge.get_parent_edge()
                require(edge is None and result["plate_chain"][-1]["fixed_plate_id"] == ANCHOR, context)
                compared_chains += 1
            if "label" in point:
                site_rows.append({**point, "position": coordinate, "engine_difference_m": distance})
    return {
        "reconstructed_points": transformed,
        "unresolved_points": unresolved,
        "compared_chains": compared_chains,
        "maximum_coordinate_difference_m": maximum,
        "tolerance_m": POINT_TOLERANCE_M,
        "site_examples": site_rows,
    }


def feature_id(item):
    return str(item.get_feature().get_feature_id())


def compare_geometry(geometry, topologies, sections, age):
    def coords(points):
        return tuple((round(lat, 7), round(lon, 7)) for lat, lon in (p.to_lat_lon() for p in points))

    def pair_list(points):
        return tuple(tuple(point) for point in points)

    def poly_geometry(item):
        poly = item.get_resolved_boundary()
        return (coords(poly.get_exterior_ring_points()), *(
            coords(poly.get_interior_ring_points(i)) for i in range(poly.get_number_of_interior_rings())
        ))

    expected_poly = Counter((feature_id(item), poly_geometry(item)) for item in topologies)
    actual_poly = Counter((item["feature_id"], tuple(map(pair_list, item["rings"])))
                          for item in geometry["polygons"])
    require(expected_poly == actual_poly, f"Resolved polygon coordinates differ at {age} Ma")
    expected_segments = Counter()
    for section in sections:
        for segment in section.get_shared_sub_segments():
            adjacent = zip(
                map(feature_id, segment.get_sharing_resolved_topologies()),
                segment.get_sharing_resolved_topology_on_left_flags(),
                segment.get_sharing_resolved_topology_geometry_reversal_flags(),
                strict=True,
            )
            expected_segments[feature_id(section), coords(segment.get_geometry()), tuple(sorted(adjacent))] += 1
    actual_segments = Counter(
        (item["feature_id"], pair_list(item["points"]),
         tuple(sorted((share["feature_id"], share["left"], share["reversed"]) for share in item["shared_by"])))
        for item in geometry["segments"]
    )
    require(expected_segments == actual_segments, f"Resolved segment coordinates or adjacency differ at {age} Ma")


def compare_topology(binary, pack, features, model):
    maximum_area = maximum_arc = 0
    notable_frames = {}
    for age in range(MAX_AGE + 1):
        detailed = age in CTRL_FRAMES
        command = ["atlas", "plate-topology", pack, age]
        if detailed:
                       command.append("--geometry")
        response = cli(binary, *command)
        got = response["statistics"]
        reference = pygplates.TopologicalSnapshot(features, model, age, anchor_plate_id=ANCHOR)
        topologies = reference.get_resolved_topologies()
        sections = reference.get_resolved_topological_sections()
        networks = sum(isinstance(item, pygplates.ResolvedTopologicalNetwork) for item in topologies)
        segments = [segment for section in sections for segment in section.get_shared_sub_segments()]
        area = sum(t.get_resolved_boundary().get_area() for t in topologies)
        arc = sum(segment.get_geometry().get_arc_length() for segment in segments)
        require(got["resolved_plates"] == len(topologies) - networks and
                got["deformation_networks"] == networks and
                got["boundary_segments"] == len(segments), f"Resolved object counts differ at {age} Ma")
        area_difference = abs(got["summed_polygon_area_steradians"] - area)
        arc_difference = abs(got["summed_segment_arc_radians"] - arc)
        require(area_difference <= AREA_TOLERANCE_SR and arc_difference <= LENGTH_TOLERANCE_RAD,
                f"Geometry metrics at {age} Ma differ by {area_difference:.6g} sr and {arc_difference:.6g} rad")
        maximum_area, maximum_arc = max(maximum_area, area_difference), max(maximum_arc, arc_difference)
        if detailed:
            compare_geometry(response["geometry"], topologies, sections, age)
            notable_frames[age] = {**got, "sha256": response["snapshot_sha256"]}
        if age % 100 == 0:
            print(f"Compared topology through {age} Ma", flush=True)
    return {
        "compared_frames": MAX_AGE + 1,
        "compared_coordinate_and_adjacency_frames_ma": sorted(CTRL_FRAMES),
        "maximum_summed_polygon_area_difference_steradians": maximum_area,
        "maximum_summed_boundary_arc_difference_radians": maximum_arc,
        "summed_area_tolerance_steradians": AREA_TOLERANCE_SR,
        "summed_arc_tolerance_radians": LENGTH_TOLERANCE_RAD,
        "control_frames": notable_frames,
    }


def check_api(binary, pack, work, manifest):
    identity = {"pack_id": manifest["id"], "version": manifest["version"]}
    points = [make_point(801, 69.875, -33.865, 151.209), make_point(9_000_001, 100, -17, 178)]
    request = work / "api-points.json"
    request.write_text(json.dumps({"format": "mantlume-plate-point-request/1", "points": points}))
    topology = cli(binary, "atlas", "plate-topology", pack, 410, "--geometry")
    rotations = cli(binary, "atlas", "reconstruct", pack, request)
    calls = (
        ("initialize", {"protocolVersion": "2025-11-25"}),
        ("tools/list", {}),
        ("tools/call", {"name": "reconstruct_plate_points", "arguments": {**identity, "points": points}}),
        ("tools/call", {"name": "read_plate_topology", "arguments": {**identity, "age_ma": 410, "include_geometry": True}}),
        ("tools/call", {"name": "read_plate_topology", "arguments": {**identity, "age_ma": 410.1}}),
        ("tools/call", {"name": "read_plate_topology", "arguments": {**identity, "version": "0.0.0", "age_ma": 410}}),
    )
    requests = "\n".join(
        json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        for i, (method, params) in enumerate(calls, 1)
    ) + "\n"
    response = subprocess.run(
        [str(binary), "mcp"], input=requests, text=True, capture_output=True, check=True,
        env={**os.environ, "PALIKOI_ATLAS_PACKS": str(pack.resolve())},
    )
    replies = {msg["id"]: msg["result"] for msg in map(json.loads, response.stdout.splitlines())}
    require(replies[1]["protocolVersion"] == "2025-11-25", "MCP protocol negotiation failed")
    listed = {item["name"] for item in replies[2]["tools"]}
    require({"reconstruct_plate_points", "read_plate_topology"} <= listed, "MCP plate tools are missing")
    require(replies[3]["structuredContent"] == rotations and replies[4]["structuredContent"] == topology,
            "MCP reconstruction or topology differs from CLI")
    require(replies[5]["isError"] and replies[6]["isError"], "MCP accepted an invalid frame or pack version")
    model = manifest["plate_model"]
    corrupt = work / "changed-pack"
    corrupt.mkdir()
    files = [
        model["rotation_poles"]["file"], model["rotation_routes"]["file"], model["snapshots"][410]["file"],
    ]
    for name in ["manifest.json", *files]:
        shutil.copyfile(pack / name, corrupt / name)
    for name, args in (
        (files[2], ("plate-topology", corrupt, "410")),
        (files[0], ("reconstruct", corrupt, request)),
        (files[1], ("reconstruct", corrupt, request)),
    ):
        with (corrupt / name).open("ab") as target:
            target.write(b" ")
        failed = subprocess.run([str(binary), "atlas", *map(str, args)], capture_output=True, text=True)
        require(failed.returncode != 0 and f"{name} differs from its SHA-256 pin" in failed.stderr,
                f"Accepted changed plate pack file {name}")
        shutil.copyfile(pack / name, corrupt / name)
    return {"mcp_contracts_equal_cli": True, "invalid_age_and_edition_rejected": True, "tampered_files_rejected": files}


def verify(binary, archive, pack, output):
    require(str(pygplates.__version__) == "1.0.0", "Use PyGPlates 1.0.0")
    manifest_path = pack / "manifest.json"
    manifest = json.loads(manifest_path.read_text())
    with tempfile.TemporaryDirectory(prefix="palikoi-plate-validation-", dir=output.parent) as stage:
        directory = Path(stage)
        extract(archive, directory)
        model = rotation_model(directory / ROTATION)
        features = [pygplates.FeatureCollection(str(directory / entry)) for entry in GEOMETRIES]
        core = "Global_EarthByte_GPlates_PresentDay_StaticPlatePolygons"
        with zipfile.ZipFile(archive) as source:
            for extension in (".shp", ".shx", ".dbf", ".prj", ".cpg", ".shp.gplates.xml"):
                file = core + extension
                path = f"{ROOT}/StaticGeometries/StaticPolygons/{file}"
                (directory / file).write_bytes(source.read(path))
        partition = pygplates.PlatePartitioner(str(directory / (core + ".shp")), model, 0)
        sites = []
        for name, lat, lon in SITES:
            polygon = partition.partition_point(pygplates.PointOnSphere(lat, lon))
            sites.append((name, lat, lon, polygon.get_feature().get_reconstruction_plate_id()))
        content = cli(binary, "atlas", "verify", pack, "--preset", manifest["id"])
        require(content["plate_model"]["snapshots"] == MAX_AGE + 1, "Snapshot count differs")
        points = compare_points(binary, pack, directory, model, manifest["plate_model"]["route_events_ma"], sites)
        print(f"Compared {points['reconstructed_points']} reconstructed coordinates", flush=True)
        topologies = compare_topology(binary, pack, features, model)
        api = check_api(binary, pack, directory, manifest)
    report = {
        "format": "mantlume-plate-validation/1",
        "scope": "Numerical agreement between Palikoi and PyGPlates for one published model",
        "source": {"archive_sha256": ARCHIVE_SHA256, "dataset": DATA_URL, "publication": PAPER_URL},
        "manifest_sha256": checksum(manifest_path),
        "mantlume_binary_sha256": checksum(binary),
        "reference": f"PyGPlates {pygplates.__version__}",
        "anchor_plate_id": ANCHOR,
        "finite_rotations": points,
        "resolved_topology": topologies,
        "offline_interface": api,
    }
    output.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("palikoi", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("pack", type=Path)
    parser.add_argument("report", type=Path)
    config = parser.parse_args()
    verify(config.palikoi.resolve(), config.archive, config.pack, config.report)
