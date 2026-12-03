"""Locate optional pinned inputs the same way as the Palikoi executable."""

import os
from pathlib import Path
import platform

SETUP_URL = (
    "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/"
    "Release-Data.md#set-up-local-reference-data"
)
BUNDLED_CAPSULE_OBSERVATIONS = Path(__file__).resolve().parents[1] / "tests/fixtures/16lzwx2-wang.json"


def reference_directory():
    configured = os.getenv("PALIKOI_REFERENCE_DATA", os.getenv("MANTLUME_REFERENCE_DATA"))
    if configured is not None:
        return Path(configured) if configured else None

    system = platform.system()
    home = os.getenv("HOME")
    if system == "Darwin":
        return Path(home) / "Library/Application Support/Palikoi/Reference Data" if home else None
    if system == "Windows":
        appdata = os.getenv("LOCALAPPDATA")
        return Path(appdata) / "Palikoi/Reference Data" if appdata else None

    directory = Path(os.getenv("XDG_CONFIG_HOME", ""))
    if not directory.is_absolute():
        if not home:
            return None
        directory = Path(home) / ".config"
    return directory / "palikoi/Reference Data"


def required_reference(name):
    if name == BUNDLED_CAPSULE_OBSERVATIONS.name:
        return BUNDLED_CAPSULE_OBSERVATIONS

    directory = reference_directory()
    path = directory / name if directory else None
    if not path or not path.is_file():
        raise FileNotFoundError(
            f"Set up local reference data for {name} using {SETUP_URL}."
        )
    return path
