"""Locate optional pinned inputs the same way as the Palikoi executable."""

import os
from pathlib import Path
import platform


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
    directory = reference_directory()
    path = directory / name if directory else None
    if not path or not path.is_file():
        raise FileNotFoundError(
            f"Place the matching {name} file in the Palikoi Reference Data folder or set PALIKOI_REFERENCE_DATA."
        )
    return path
