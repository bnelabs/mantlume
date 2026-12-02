#!/usr/bin/env python3
"""Reopen official publisher snapshots and compare the offline CLI and MCP records."""

import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[1]
MCP = ("2025-03-26", "2025-06-18", "2025-11-25")


def verify(binary, sources, output):
    fixture = json.loads((ROOT / "tests/fixtures/disciplinary-source-controls.json").read_bytes())
    output.mkdir(parents=True)

    def cli(*args):
        return json.loads(subprocess.check_output([binary, "atlas", *map(str, args)]))

    packs, calls, evidence = [], [], {}

    def record(pack, metadata, layer, feature, site=None):
        packs.append(pack)
        expected = cli("feature", pack, layer, feature)
        identity = {"pack_id": metadata["id"], "version": metadata["version"], "layer": layer}
        calls.append(("read_atlas_feature", {**identity, "feature_id": feature}, expected))
        if site:
            lat, lon = site
            result = cli("inspect", pack, lat, lon)
            field = result["layers"][0]["data"]
            assert expected in field if isinstance(field, list) else field["match"] == expected
            calls.append(("inspect_atlas_packs", {
                "body": "Earth", "latitude": lat, "longitude": lon,
            }, result))
        return expected["attributes"]["original"]

    def atlas(key, product, filename, site=None):
        source = sources / filename
        pack = output / key
        expected = fixture[key]
        query = cli("source-query", product)["url"]
        launch = cli("source-report", product, source)
        metadata = cli("import-source", product, source, pack, key, "--request", "all",
                       launch["product"]["default_count"], 0)
        assert cli("verify", pack) == metadata
        raw = (pack / "publisher-response.json").read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        provenance = metadata["layers"][0]["publisher_response"]
        assert raw == source.read_bytes() and digest == provenance["sha256"] == launch["response_sha256"]
        assert provenance["query_url"] == query
        evidence[key] = {"response_sha256": digest, "query": query, "atlas_features": launch["atlas_features"]}
        return pack, metadata, record(pack, metadata, product, expected["feature_id"], site)

    def site(key):
        return [fixture[key][name] for name in ("latitude", "longitude")]

    def ages(record):
        return [record["age_range"][key] for key in ("older_ma", "younger_ma")]

    macro = fixture["macrostrat"]
    pack, _, polygon = atlas("macrostrat", "macrostrat-map", "macrostrat-geojson.json", site("macrostrat"))
    assert ages(polygon) == macro["bounds_ma"] and polygon["source_map_scale"] == macro["scale"]
    assert polygon["source_properties"]["source_id"] == macro["survey_id"] and polygon["citation_url"] == macro["survey_doi"]
    lat, lon = macro["outside_latitude"], macro["outside_longitude"]
    outside = cli("inspect", pack, lat, lon)
    assert outside["layers"][0]["data"] == []
    calls.append(("inspect_atlas_packs", {"body": "Earth", "latitude": lat, "longitude": lon}, outside))
    for product, filename in (("macrostrat-columns", "macrostrat-columns.json"),
                              ("macrostrat-map-sources", "macrostrat-source34.json")):
        assert cli("source-report", product, sources / filename)["records_returned"] > 0

    _, _, fossil = atlas("fossils", "pbdb-fossil-collections", "pbdb-dorset.json", site("fossils"))
    assert fossil["collection_id"] == fixture["fossils"]["collection"] and ages(fossil) == fixture["fossils"]["bounds_ma"]
    rows = json.loads((sources / "pbdb-dorset.json").read_bytes())["records"]
    assert len(rows) == fixture["fossils"]["occurrences"] and rows == fossil["source_occurrences"]
    assert fossil["coordinate_precision_code"] == fixture["fossils"]["precision_code"] and fossil["horizontal_accuracy_m"] is None
    evidence["fossils"]["occurrences_per_collection"] = len(rows)

    pack, metadata, borehole = atlas("borehole", "bgs-boreholes", "bgs-sobi-london.json", site("borehole"))
    expected = fixture["borehole"]
    assert (borehole["borehole_id"], borehole["reported_length_m"], borehole["horizontal_accuracy_m"],
            borehole["source_log_url"]) == (expected["reference"], expected["length_m"],
                                            expected["precision_m"], expected["scan"])
    layer = "bgs-boreholes"
    section = cli("subsurface", pack, layer, *expected["section"].values())
    verify_case = next(column for column in section["columns"] if column["borehole_id"] == expected["reference"])
    assert verify_case["index_record"] == borehole and verify_case["record_kind"] == "publisher_borehole_index"
    for key in ("distance_m", "cross_track_m"):
        assert math.isclose(verify_case[key], expected[key], rel_tol=0, abs_tol=1e-5)
    assert len(section["columns"]) == evidence["borehole"]["atlas_features"]
    target = output / "borehole-section.csv"
    subprocess.run([binary, "atlas", "subsurface", str(pack), layer,
                    *map(str, expected["section"].values()), target], check=True, capture_output=True)
    with target.open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    index = next(row for row in rows if row["borehole_id"] == expected["reference"])
    assert float(index["bottom_m"]) == expected["length_m"] and json.loads(index["original_row_json"]) == borehole
    assert index["source_sha256"] == evidence["borehole"]["response_sha256"]
    calls.append(("read_subsurface_section", {"pack_id": metadata["id"], "version": metadata["version"],
                                             "layer": layer, **expected["section"]}, section))
    evidence["borehole"]["section_columns"] = len(rows)

    _, _, engineering = atlas("engineering", "bgs-engineering-bedrock", "engineering-polygons", site("borehole"))
    assert engineering["engineering_class"] == fixture["engineering"]["classification"]
    assert engineering["source_map_scale"] == fixture["engineering"]["scale"]

    _, _, fault = atlas("fault", "usgs-quaternary-faults", "usgs-live.json")
    fields = ("fault_id", "section_id", "source_map_scale", "mapping_method", "mapped_certainty", "activity_age_class")
    assert tuple(fault[k] for k in fields) == tuple(fixture["fault"][k] for k in (
        "fault_id", "section_id", "source_scale", "method", "certainty", "age"))
    _, _, rock = atlas("rock", "bgs-rock-specimens", "kinnairdy-live.json")
    assert rock["britrocks_sample_id"] == fixture["rock"]["sample_id"]
    assert rock["registration"] == fixture["rock"]["registration"]
    assert rock["field_of_view_mm_approx"] == fixture["rock"]["field_of_view_mm_approx"]
    assert fixture["rock"]["source_assay_id"] == json.loads(
        (ROOT / "examples/buchan-kinnairdy-coupled-setup.json").read_bytes())["assay"]["sample_id"]

    for control in fixture["petrology"]["files"]:
        part = control["part"]
        key = f"georoc-{part}"
        source = sources / f"geo-anatolia-{part}.csv"
        pack = output / key
        metadata = cli("import-georoc", source, pack, key, 1, 25)
        value = record(pack, metadata, "georoc-anatolia-iran", control["sample_id"])
        with source.open(encoding="cp1252", newline="") as handle:
            raw = next(csv.DictReader(handle))
        assert value["file_doi"] == control["doi"] and value["source_properties"]["MATERIAL"] == raw["MATERIAL"]
        assert value["original_studies"] and "SIO2(WT%)" in value["source_properties"]
        assert value["source_properties"]["SIO2(WT%)"] == raw["SIO2(WT%)"]
        assert (pack / "publisher-response.csv").read_bytes() == source.read_bytes()
        assert metadata["layers"][0]["coverage"].endswith(str(control["total_rows"]))
        evidence[key] = {"doi": control["doi"], "records": 25, "source_rows": control["total_rows"]}

    for protocol in MCP:
        env = {**os.environ, "PALIKOI_ATLAS_PACKS": os.pathsep.join(map(str, packs))}
        messages = [{"id": 1, "method": "initialize", "params": {"protocolVersion": protocol}},
                    {"method": "notifications/initialized"}]
        requests = [("list_geology_sources", {}, {"sources": cli("sources")}), *calls]
        for number, (method, arguments, _) in enumerate(requests, 2):
            messages.append({"id": number, "method": "tools/call",
                             "params": {"name": method, "arguments": arguments}})
        stream = "".join(json.dumps({"jsonrpc": "2.0", **m}) + "\n" for m in messages)
        answers = subprocess.run([binary, "mcp"], env=env, input=stream, text=True, check=True, capture_output=True)
        replies = list(map(json.loads, answers.stdout.splitlines()))
        assert replies[0]["result"]["protocolVersion"] == protocol
        for answer, (method, _, expected) in zip(replies[1:], requests, strict=True):
            actual = answer["result"]["structuredContent"]
            if method == "inspect_atlas_packs":
                actual = next(item for item in actual["packs"] if item["pack"] == expected["pack"])
            assert actual == expected, (method, protocol)

    raw = packs[0] / "publisher-response.json"
    with raw.open("ab") as handle:
        handle.write(b"\n")
    failed = subprocess.run([binary, "atlas", "verify", raw.parent], text=True, capture_output=True)
    assert failed.returncode and "SHA-256" in failed.stderr
    raw.write_bytes((sources / "macrostrat-geojson.json").read_bytes())
    return {"controls": evidence, "mcp_protocols": MCP, "mcp_matched_calls": len(calls) + 1,
            "publisher_response_tampering_rejected": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "publisher_responses", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    report = verify(args.binary.resolve(), args.publisher_responses, args.output)
    (args.output / "verification.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
