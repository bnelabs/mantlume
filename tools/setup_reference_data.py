"""Verify, install, or regenerate Palikoi's pinned local reference data."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from local_reference import reference_directory

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "docs/release-data-sources.json"
MAX_BYTES = 16 * 1024 * 1024
RECIPES = {
    "metapelite": ("metapelite-thermo-v1.json",),
    "metabasite-live": ("metabasite-live-gibbs.json",),
    "igneous-live": ("igneous-live-gibbs.json",),
    "igneous-hb-corrected-live": ("igneous-hb-corrected-gibbs.json",),
    "acebuches": ("acebuches-metabasite.mtp", "acebuches-metabasite.json"),
    "16lzwx2": ("16lzwx2-metabasite.mtp", "16lzwx2-metabasite.json"),
    "glen-roy": ("glen-roy-whole-rock.mtp", "glen-roy-whole-rock.json"),
}


def catalog(groups=(), *, external_only=True):
    sources = json.loads(MANIFEST.read_text(encoding="utf-8"))["sources"]
    eligible = {
        source["id"]: source for source in sources
        if not external_only or source.get("release_preview")
    }
    unknown = set(groups) - eligible.keys()
    if unknown:
        raise ValueError("Unknown reference data group: " + ", ".join(sorted(unknown)))
    files = {}
    defaults = (group for group, source in eligible.items() if not source.get("optional_research"))
    for group in dict.fromkeys(groups or defaults):
        for relative, digest in eligible[group]["files_sha256"].items():
            path = Path(relative)
            name = path.name
            if name in files or not re.fullmatch(r"[a-f0-9]{64}", digest):
                raise ValueError(f"Duplicate filename or invalid SHA-256 for {relative}.")
            files[name] = (path, digest)
    return files


def checked_bytes(path, digest):
    with path.open("rb") as handle:
        data = handle.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES or hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"{path} does not match the pinned SHA-256 {digest}.")
    return data


def verified_files(source, entries):
    data = {}
    failures = []
    for name, (relative, digest) in entries.items():
        path = source / name
        if not path.exists() and (source / relative).is_file():
            path = source / relative
        try:
            data[name] = checked_bytes(path, digest)
        except (OSError, ValueError) as error:
            failures.append(str(error))
    if failures:
        raise ValueError("\n".join(failures))
    return data


def install(destination, files):
    destination.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        target = destination / name
        descriptor, name = tempfile.mkstemp(dir=destination, prefix=".palikoi-reference-")
        temporary = Path(name)
        try:
            with os.fdopen(descriptor, "wb") as handle:
                handle.write(data)
            os.replace(temporary, target)
        finally:
            temporary.unlink(missing_ok=True)


def build(args, destination, entries):
    names = RECIPES[args.recipe]
    with tempfile.TemporaryDirectory(prefix="palikoi-reference-build-") as scratch:
        stage = Path(scratch)
        env = dict(os.environ, PALIKOI_REFERENCE_DATA=str(stage))
        tools = ROOT / "tools"
        outputs = [stage / name for name in names]

        if args.recipe == "glen-roy":
            manifest = args.glen_roy_manifest or destination / names[1]
            outputs[1].write_bytes(checked_bytes(manifest, entries[names[1]][1]))
            command = [tools / "prepare_glen_roy_equilibria.py", *outputs[:1], "--manifest", outputs[1]]
        else:
            if args.sampler is None:
                raise ValueError(f"Pass --sampler with the pinned MAGEMin executable for {args.recipe}.")
            sampler = args.sampler.resolve(strict=True)
            systems = {"metapelite": "mp", "metabasite-live": "mb", "igneous-live": "ig",
                       "igneous-hb-corrected-live": "ig"}
            if args.recipe in systems:
                command = [tools / "prepare_metapelite_thermodynamics.py", sampler, *outputs]
                command += ["--system", systems[args.recipe]]
                if args.recipe == "igneous-hb-corrected-live":
                    command.append("--correct-igneous-hornblende")
            else:
                if args.recipe == "16lzwx2":
                    observations = catalog(("wang-16lzwx2-observations",), external_only=False)
                    verified_files(ROOT, observations)
                command = [
                    tools / "prepare_metabasite_equilibria.py", sampler, *outputs, "--series", args.recipe
                ]
        subprocess.run([sys.executable, "-B", *command], env=env, check=True)
        files = verified_files(stage, {name: entries[name] for name in names})
        install(destination, files)
        return len(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    check = commands.add_parser("check", help="Check the selected files and SHA-256 digests.")
    copy = commands.add_parser("install", help="Check and install licensed local files.")
    copy.add_argument("source", type=Path)
    for command in (check, copy):
        command.add_argument("--group", action="append", default=[], help="Select a group from the release manifest.")
    generate = commands.add_parser("build", help="Run a pinned calibration recipe and install verified outputs.")
    generate.add_argument("recipe", choices=RECIPES)
    generate.add_argument("--sampler", type=Path, help="Path to a preparation-only MAGEMin sampler.")
    generate.add_argument("--glen-roy-manifest", type=Path, help="Exact Glen Roy JSON manifest.")
    for command in (check, copy, generate):
        command.add_argument("--destination", type=Path, help="Override the Palikoi Reference Data folder.")

    args = parser.parse_args()
    destination = args.destination or reference_directory()
    if destination is None:
        parser.error("The reference directory is disabled or unavailable. Pass --destination.")
    try:
        if args.action == "build":
            groups = (f"{args.recipe}-calibration",) if args.recipe.endswith("-live") else ()
            count = build(args, destination, catalog(groups))
        else:
            files = verified_files(args.source if args.action == "install" else destination, catalog(args.group))
            if args.action == "install":
                install(destination, files)
            count = len(files)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Palikoi reference data: {error}", file=sys.stderr)
        return 1
    print(f"Verified {count} reference files in {destination}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
