#!/usr/bin/env python3
"""Prepare a versioned AUR recipe with exact verified Linux archive digests."""

import argparse
from pathlib import Path

from package_cli import VERSION, digest


def generate(version, x86, arm, output):
    if VERSION.fullmatch(version) is None:
        raise ValueError("Supply the exact SemVer version without its v prefix.")
    pkgver = version.replace("-", ".", 1)
    url = f"https://github.com/bnelabs/telludeck/releases/download/v{version}"
    entries = []
    for name, archive in [("x86_64", x86), ("aarch64", arm)]:
        if archive is None:
            continue
        expected = f"telludeck-{version}-linux-{name}.tar.gz"
        if archive.name != expected:
            raise ValueError(f"Expected {expected}.")
        entries.append((name, f"{url}/{expected}", digest(archive)))
    output.mkdir()
    architectures = " ".join(f"'{arch}'" for arch, _, _ in entries)
    metadata = ""
    for arch, link, checksum in entries:
        metadata += f"source_{arch}=('{link}')\nsha256sums_{arch}=('{checksum}')\n"
    pkgbuild = f"""pkgname=telludeck-bin
pkgver={pkgver}
pkgrel=1
pkgdesc='Offline geoscience workbench CLI and local MCP tools'
arch=({architectures})
url='https://github.com/bnelabs/telludeck'
license=('Apache-2.0')
depends=('glibc' 'gcc-libs')
provides=('telludeck')
conflicts=('telludeck')
{metadata}
package() {{
    cd "$srcdir/telludeck-{version}-linux-$CARCH"
    install -Dm755 telludeck "$pkgdir/usr/bin/telludeck"
    ln -s telludeck "$pkgdir/usr/bin/mantlume"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
    install -Dm644 NOTICE "$pkgdir/usr/share/licenses/$pkgname/NOTICE"
    install -Dm644 Downloads.md "$pkgdir/usr/share/doc/$pkgname/Downloads.md"
    install -Dm644 release-data-sources.json "$pkgdir/usr/share/doc/$pkgname/release-data-sources.json"
    install -Dm644 build-info.json "$pkgdir/usr/share/doc/$pkgname/build-info.json"
}}
"""
    info = [
        "pkgbase = telludeck-bin",
        "\tpkgdesc = Offline geoscience workbench CLI and local MCP tools",
        f"\tpkgver = {pkgver}", "\tpkgrel = 1",
        "\turl = https://github.com/bnelabs/telludeck",
        *(f"\tarch = {arch}" for arch, *_ in entries),
        "\tlicense = Apache-2.0", "\tdepends = glibc", "\tdepends = gcc-libs",
        "\tprovides = telludeck", "\tconflicts = telludeck",
    ]
    for arch, link, checksum in entries:
        info += [f"\tsource_{arch} = {link}", f"\tsha256sums_{arch} = {checksum}"]
    info += ["", "pkgname = telludeck-bin", ""]
    (output / "PKGBUILD").write_text(pkgbuild, encoding="utf-8")
    (output / ".SRCINFO").write_text("\n".join(info), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("x86_64_archive", type=Path)
    parser.add_argument("new_output_directory", type=Path)
    parser.add_argument("--arm-archive", type=Path, help="Use after separate Arch Linux ARM validation.")
    args = parser.parse_args()
    generate(args.version, args.x86_64_archive, args.arm_archive, args.new_output_directory)
