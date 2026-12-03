#!/usr/bin/env python3
"""Verify the packaged Palikoi executable and three versions of local MCP."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess

PROTOCOLS = ("2025-03-26", "2025-06-18", "2025-11-25")
SCHEMA_TYPES = {"array": list, "object": dict, "string": str}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def smoke(binary, version, build_info):
    env = {**os.environ, "PALIKOI_ATLAS_PACKS": "", "PALIKOI_REFERENCE_DATA": ""}

    def run(*args, data=None, executable=binary, cwd=None):
        return subprocess.run(
            [executable, *args], input=data, text=True, encoding="utf-8",
            capture_output=True, check=True, timeout=120, env=env, cwd=cwd,
        ).stdout

    expected = f"Palikoi {version}"
    assert run("--version").strip() == expected
    assert "offline geoscience workbench" in run("--help")
    simulation = json.loads(run("simulate", "--frames", "81"))
    assert len(simulation["points"]) == 81
    alias = binary.with_name(f"mantlume{binary.suffix}")
    binary_hash = digest(binary)
    if build_info is not None:
        metadata = json.loads(build_info.read_text(encoding="utf-8"))
        assert binary_hash == metadata["standalone_binary_sha256"]
        wrapper = alias.with_suffix(".cmd")
        if binary.suffix == ".exe" and wrapper.is_file():
            assert not alias.exists()
            command = ("/d", "/c", f".\\{wrapper.name}")
            assert run(*command, "--version", executable="cmd.exe", cwd=wrapper.parent).strip() == expected
            assert json.loads(run(*command, "simulate", "--frames", "81", executable="cmd.exe", cwd=wrapper.parent)) == simulation
        else:
            assert digest(alias) == binary_hash
            assert run("--version", executable=alias).strip() == expected
    for protocol in PROTOCOLS:
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": protocol}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "list_atlas_packs"}},
            {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "simulate_calcite"}},
        ]
        requests = "\n".join(map(json.dumps, messages)) + "\n"
        init, tools, packs, calcite = map(json.loads, run("mcp", data=requests).splitlines())
        assert init["result"]["protocolVersion"] == protocol
        assert init["result"]["serverInfo"] == {"name": "palikoi", "version": version}
        descriptors = {tool["name"]: tool for tool in tools["result"]["tools"]}
        assert "read_study_observations" in descriptors
        assert packs["result"]["structuredContent"] == {"packs": []}
        assert calcite["result"]["structuredContent"] == simulation
        for name, reply in (("list_atlas_packs", packs), ("simulate_calcite", calcite)):
            result = reply["result"]
            assert json.loads(result["content"][0]["text"]) == result["structuredContent"]
            if protocol == PROTOCOLS[0]:
                assert "outputSchema" not in descriptors[name]
            else:
                schema = descriptors[name]["outputSchema"]
                assert schema["type"] == "object"
                for field in schema["required"]:
                    kind = SCHEMA_TYPES[schema["properties"][field]["type"]]
                    assert isinstance(result["structuredContent"][field], kind)
    print(json.dumps({
        "format": "palikoi-package-smoke/1",
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "os": platform.platform(), "machine": platform.machine(), "version": version,
        "cli": "passed", "mcp_protocols": PROTOCOLS, "simulation_matches_cli": True,
        "binary_sha256": binary_hash, "legacy_alias_checked": build_info is not None,
    }, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("version")
    parser.add_argument("--build-info", type=Path)
    args = parser.parse_args()
    smoke(args.binary.absolute(), args.version, args.build_info)
