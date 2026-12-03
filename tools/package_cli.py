#!/usr/bin/env python3
"""Stage matching Windows or Linux CLI downloads from a clean SemVer tag."""

import argparse
import hashlib
import json
from pathlib import Path
import platform
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    "x86_64-pc-windows-msvc": ("windows", "x86_64", 0x8664),
    "aarch64-pc-windows-msvc": ("windows", "arm64", 0xAA64),
    "x86_64-unknown-linux-gnu": ("linux", "x86_64", 62),
    "aarch64-unknown-linux-gnu": ("linux", "aarch64", 183),
}
VERSION = re.compile(r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?")
DEB_ARCHITECTURES = {"x86_64": "amd64", "aarch64": "arm64"}
WINDOWS_ALIAS = b'@echo off\r\n"%~dp0palikoi.exe" %*\r\nexit /b %errorlevel%\r\n'


def asset_name(version, target, package_format):
    """Use the published download names independently of distro package revisions."""
    if VERSION.fullmatch(version) is None:
        raise ValueError("Supply the exact SemVer version without its v prefix.")
    system, arch, _ = TARGETS[target]
    if package_format == "archive":
        extension = "zip" if system == "windows" else "tar.gz"
        return f"palikoi-{version}-{system}-{arch}.{extension}"
    if system == "linux" and package_format == "deb":
        return f"palikoi-{version}-ubuntu-{DEB_ARCHITECTURES[arch]}.deb"
    if system == "linux" and package_format == "rpm":
        return f"palikoi-{version}-fedora-{arch}.rpm"
    raise ValueError(f"{target} does not support the {package_format} format.")


def positive_revision(value):
    revision = int(value)
    if revision < 1:
        raise argparse.ArgumentTypeError("The package revision must be a positive integer.")
    return revision


def check_output(*command):
    return subprocess.check_output(command, cwd=ROOT, text=True, encoding="utf-8").strip()


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def binary_machine(binary, system):
    with binary.open("rb") as file:
        head = file.read(64)
        if system == "linux" and head.startswith(b"\x7fELF\x02\x01"):
            return struct.unpack_from("<H", head, 18)[0]
        if system == "windows" and head.startswith(b"MZ"):
            file.seek(struct.unpack_from("<I", head, 60)[0])
            signature, machine = struct.unpack("<4sH", file.read(6))
            if signature == b"PE\0\0":
                return machine
    raise ValueError(f"{binary.name} does not have a valid {system} executable header.")


def docs(destination):
    destination.mkdir(parents=True)
    for path in ("LICENSE", "NOTICE", "docs/release-data-sources.json", "docs/wiki/Downloads.md"):
        shutil.copy2(ROOT / path, destination / Path(path).name)


def deb(stage, binary, version, arch, destination, revision):
    deb_arch = DEB_ARCHITECTURES[arch]
    package = stage / "deb"
    data = package / "usr/bin"
    control = package / "DEBIAN"
    docs(package / "usr/share/doc/palikoi")
    data.mkdir(parents=True)
    control.mkdir()
    shutil.copy2(binary, data / "palikoi")
    (data / "mantlume").symlink_to("palikoi")
    maintainer = check_output("git", "show", "-s", "--format=%an <%ae>", "HEAD")
    if "\n" in maintainer or re.fullmatch(r"[^<>]+ <[^<>\s]+@[^<>\s]+>", maintainer) is None:
        raise ValueError("The tagged commit must carry a valid package maintainer identity.")
    (control / "control").write_text(
        f"Package: palikoi\nVersion: {version}-{revision}\nArchitecture: {deb_arch}\n"
        f"Maintainer: {maintainer}\nHomepage: https://github.com/bnelabs/palikoi\n"
        "Provides: mantlume\nConflicts: mantlume\nReplaces: mantlume\n"
        "Section: science\nPriority: optional\nDepends: libc6, libgcc-s1\n"
        "Description: offline geoscience workbench CLI and local MCP tools\n",
        encoding="utf-8",
    )
    subprocess.run(["dpkg-deb", "--build", "--root-owner-group", package, destination], check=True)


def rpm(stage, binary, version, arch, destination, revision):
    tree = stage / "rpm"
    for name in ("BUILD", "BUILDROOT", "RPMS", "SOURCES", "SPECS", "SRPMS"):
        (tree / name).mkdir(parents=True)
    sources = tree / "SOURCES"
    shutil.copy2(binary, sources / "palikoi")
    docs(sources / "documents")
    spec = tree / "SPECS/palikoi.spec"
    spec.write_text(f"""%global debug_package %{{nil}}
%global __os_install_post %{{nil}}
%global _build_id_links none
Name: palikoi
Version: {version}
Release: {revision}
Summary: Offline geoscience workbench CLI and local MCP tools
License: Apache-2.0
URL: https://github.com/bnelabs/palikoi
BuildArch: {arch}
Provides: mantlume = %{{version}}-%{{release}}
Obsoletes: mantlume < %{{version}}-%{{release}}

%description
Palikoi inspects source evidence and replays scientific projects offline.

%install
install -D -m 0755 %{{_sourcedir}}/palikoi %{{buildroot}}%{{_bindir}}/palikoi
ln -s palikoi %{{buildroot}}%{{_bindir}}/mantlume
install -d %{{buildroot}}%{{_docdir}}/palikoi %{{buildroot}}%{{_licensedir}}/palikoi
install -m 0644 %{{_sourcedir}}/documents/Downloads.md %{{_sourcedir}}/documents/release-data-sources.json %{{buildroot}}%{{_docdir}}/palikoi
install -m 0644 %{{_sourcedir}}/documents/LICENSE %{{_sourcedir}}/documents/NOTICE %{{buildroot}}%{{_licensedir}}/palikoi

%files
%{{_bindir}}/palikoi
%{{_bindir}}/mantlume
%doc %{{_docdir}}/palikoi
%license %{{_licensedir}}/palikoi
""", encoding="utf-8")
    subprocess.run(["rpmbuild", "-bb", "--define", f"_topdir {tree}", spec], check=True)
    built, = (tree / "RPMS").rglob("palikoi-*.rpm")
    shutil.copy2(built, destination)


def package(binary, target, output, formats, revision):
    if revision < 1:
        raise ValueError("The package revision must be a positive integer.")
    system, arch, machine = TARGETS[target]
    native_arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine().lower())
    expected_arch = "aarch64" if arch == "arm64" else arch
    if platform.system().lower() != system or native_arch != expected_arch:
        raise ValueError(f"Stage {target} on its native OS and architecture.")
    if binary_machine(binary, system) != machine:
        raise ValueError(f"The executable header does not match {target}.")
    tag = check_output("git", "describe", "--tags", "--exact-match", "HEAD")
    version = tag.removeprefix("v")
    if tag != f"v{version}" or VERSION.fullmatch(version) is None:
        raise ValueError("Check out the exact v-prefixed SemVer tag.")
    if check_output("git", "status", "--porcelain", "--untracked-files=all"):
        raise ValueError("Stage the download from a clean tagged checkout.")
    if check_output(binary, "--version") != f"Palikoi {version}":
        raise ValueError("The binary's version differs from the selected tag.")
    if system == "windows" and any(item != "archive" for item in formats):
        raise ValueError("Windows targets use the ZIP archive format.")
    output.mkdir()
    name = f"palikoi-{version}-{system}-{arch}"
    archive_member = "palikoi.exe" if system == "windows" else "palikoi"
    info = {
        "version": version, "tag": tag, "commit": check_output("git", "rev-parse", "HEAD"),
        "system": system, "architecture": arch, "rust_target": target,
        "host": platform.platform(), "capabilities": ["CLI", "MCP"],
        "standalone_binary_sha256": digest(binary),
    }
    if system == "linux":
        version_info = check_output("readelf", "--version-info", str(binary))
        required = set(re.findall(r"\bGLIBC_(\d+(?:\.\d+)+)\b", version_info))
        info["glibc_symbol_floor"] = max(required, key=lambda value: tuple(map(int, value.split("."))), default=None)
    with tempfile.TemporaryDirectory(prefix="palikoi-staging-") as scratch:
        stage = Path(scratch)
        if "archive" in formats:
            content = stage / name
            docs(content)
            shutil.copy2(binary, content / archive_member)
            if system == "windows":
                (content / "mantlume.cmd").write_bytes(WINDOWS_ALIAS)
            else:
                (content / "mantlume").symlink_to(archive_member)
            (content / "build-info.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
            destination = output / asset_name(version, target, "archive")
            if system == "windows":
                with zipfile.ZipFile(destination, "x", compression=zipfile.ZIP_DEFLATED) as archive:
                    for path in sorted(content.iterdir()):
                        archive.write(path, f"{name}/{path.name}")
            else:
                with tarfile.open(destination, "x:gz") as archive:
                    archive.add(content, arcname=name)
        distro_version = version.replace("-", "~", 1).replace("-", ".")
        if "deb" in formats:
            deb(stage, binary, distro_version, arch, output / asset_name(version, target, "deb"), revision)
        if "rpm" in formats:
            rpm(stage, binary, distro_version, arch, output / asset_name(version, target, "rpm"), revision)
    (output / "build-info.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    checksums = "".join(f"{digest(asset)}  {asset.name}\n" for asset in sorted(output.iterdir()) if asset.is_file())
    (output / "SHA256SUMS.txt").write_text(checksums, encoding="ascii")


def main():
    if sys.argv[1:2] == ["asset-name"]:
        parser = argparse.ArgumentParser(prog=f"{Path(sys.argv[0]).name} asset-name")
        parser.add_argument("version")
        parser.add_argument("target", choices=TARGETS)
        parser.add_argument("format", choices=("archive", "deb", "rpm"))
        args = parser.parse_args(sys.argv[2:])
        try:
            print(asset_name(args.version, args.target, args.format))
        except ValueError as error:
            parser.error(str(error))
        return

    parser = argparse.ArgumentParser(description=__doc__, epilog="Use ‘asset-name VERSION TARGET FORMAT’ to print a download name.")
    parser.add_argument("binary", type=Path)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("new_output_directory", type=Path)
    parser.add_argument("--format", action="append", choices=("archive", "deb", "rpm"))
    parser.add_argument("--package-revision", type=positive_revision, default=1)
    args = parser.parse_args()
    package(args.binary.resolve(), args.target, args.new_output_directory.resolve(),
            tuple(args.format or ["archive"]), args.package_revision)


if __name__ == "__main__":
    main()
