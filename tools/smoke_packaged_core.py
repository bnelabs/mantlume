#!/usr/bin/env python3
"""Check a packaged Mantlume executable and the local MCP handshake."""

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
from datetime import datetime, timezone

PROTOCOLS = ("2025-03-26", "2025-06-18", "2025-11-25")


def smoke(binary, version):
    env = {**os.environ, "MANTLUME_ATLAS_PACKS": ""}
    def run(*args, data=None):
        return subprocess.run(
            [binary, *args], input=data, text=True, encoding="utf-8",
            capture_output=True, check=True, timeout=120, env=env,
        ).stdout

    assert run("--version").strip() == f"Mantlume {version}"
    assert "offline geoscience workbench" in run("--help")
    simulation = json.loads(run("simulate", "--frames", "9"))
    assert simulation["model"]
    for protocol in PROTOCOLS:
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": protocol}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "list_atlas_packs"}},
        ]
        init, tools, packs = map(json.loads, run("mcp", data="\n".join(map(json.dumps, messages)) + "\n").splitlines())
        assert init["result"]["protocolVersion"] == protocol
        assert init["result"]["serverInfo"]["version"] == version
        assert "read_study_observations" in {tool["name"] for tool in tools["result"]["tools"]}
        assert packs["result"]["structuredContent"] == {"packs": []}
    print(json.dumps({
        "format": "mantlume-package-smoke/1",
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "os": platform.platform(), "machine": platform.machine(), "version": version,
        "cli": "passed", "mcp_protocols": PROTOCOLS,
    }, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("version")
    args = parser.parse_args()
    binary = Path(args.binary).resolve() if Path(args.binary).is_file() else args.binary
    smoke(binary, args.version)
