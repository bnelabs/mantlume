#!/usr/bin/env python3
"""Record a staged Apple Silicon preview or launch its exact signed archive."""

import json
import os
from pathlib import Path
import platform
import plistlib
import subprocess
import sys

from smoke_packaged_core import digest
from verify_research_release import verify_data_manifest


POLICY = '(version 1) (allow default) (deny network*)'


def record(binary, version, output):
    metadata = {
        "version": version, "tag": f"v{version}",
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
        "system": "macos", "architecture": "arm64", "host": platform.platform(),
        "capabilities": ["macOS desktop", "CLI", "MCP"],
        "standalone_binary_sha256": digest(binary),
    }
    (output / "build-info.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")


def check(download, extracted):
    assert platform.machine() == "arm64", platform.machine()
    subprocess.run(["shasum", "-a", "256", "-c", "SHA256SUMS.txt"], cwd=download, check=True, stdout=sys.stderr)
    build_file = download / "build-info.json"
    info = json.loads(build_file.read_text())
    version = info["version"]
    archive = download / f"palikoi-{version}-macos-arm64.zip"
    extracted.mkdir()
    subprocess.run(["ditto", "-x", "-k", archive, extracted], check=True)
    app = extracted / "Palikoi.app"
    binary = app / "Contents/MacOS/palikoi"
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    with (app / "Contents/Info.plist").open("rb") as stream:
        plist = plistlib.load(stream)
    assert plist["CFBundleIdentifier"] == "com.bnelabs.palikoi"
    assert plist["CFBundleDisplayName"] == "Palikoi"
    assert plist["CFBundleShortVersionString"] == version
    assert digest(binary) == info["standalone_binary_sha256"]
    inventory = verify_data_manifest(binary)
    smoke = subprocess.check_output([
        "sandbox-exec", "-p", POLICY, sys.executable, "-B",
        Path(__file__).with_name("smoke_packaged_core.py"), binary, version,
        "--build-info", build_file,
    ], text=True)
    captures = extracted / "captures"
    captures.mkdir()
    env = {**os.environ, "PALIKOI_QA_CAPTURE": str(captures), "PALIKOI_QA_SITE": "0",
           "PALIKOI_ONLINE_IMAGERY": "0", "PALIKOI_ATLAS_PACKS": "", "PALIKOI_REFERENCE_DATA": ""}
    subprocess.run(["sandbox-exec", "-p", POLICY, binary], env=env, check=True, timeout=75)
    screenshot = captures / "site.png"
    assert screenshot.is_file() and screenshot.stat().st_size > 1024
    report = {"host": platform.platform(), "bundle_id": plist["CFBundleIdentifier"],
              "archive_sha256": digest(archive), "desktop_capture_sha256": digest(screenshot),
              "data_inventory": inventory, "core": json.loads(smoke)}
    dmg = download / f"palikoi-{version}-macos-arm64.dmg"
    if dmg.is_file():
        subprocess.run(["hdiutil", "verify", dmg], check=True, stdout=sys.stderr)
        mount_dir = extracted / "dmg-mount"
        mount_dir.mkdir()
        subprocess.run(["hdiutil", "attach", dmg, "-nobrowse", "-readonly", "-mountpoint", mount_dir],
                       check=True, stdout=sys.stderr)
        try:
            apps_link = mount_dir / "Applications"
            assert apps_link.is_symlink() and os.readlink(apps_link) == "/Applications"
            dmg_app = mount_dir / "Palikoi.app"
            subprocess.run(["codesign", "--verify", "--deep", "--strict", dmg_app], check=True)
            assert digest(dmg_app / "Contents/MacOS/palikoi") == info["standalone_binary_sha256"]
        finally:
            if subprocess.run(["hdiutil", "detach", mount_dir], stdout=sys.stderr).returncode != 0:
                subprocess.run(["hdiutil", "detach", "-force", mount_dir], check=True, stdout=sys.stderr)
        report["dmg_sha256"] = digest(dmg)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    if sys.argv[1] == "record":
        record(Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]))
    elif sys.argv[1] == "check":
        check(Path(sys.argv[2]), Path(sys.argv[3]))
    else:
        raise SystemExit("Use record or check.")
