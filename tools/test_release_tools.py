import argparse
from contextlib import redirect_stderr
from hashlib import sha256
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_markdown_links import broken_links
from package_cli import asset_name, package, positive_revision
from prepare_arch_recipe import generate
from prepare_ihfc_control import SHEET, WORKBOOK, extract_rows
from prepare_metabasite_equilibria import custom_axes, grid_axes, grid_nodes
from setup_reference_data import main as setup_reference_data


class PackageTests(unittest.TestCase):
    def test_native_asset_names_match_published_previews(self):
        version = "0.9.0-alpha.8"
        for arch, deb_arch in (("x86_64", "amd64"), ("aarch64", "arm64")):
            target = f"{arch}-unknown-linux-gnu"
            with self.subTest(target=target):
                self.assertEqual(asset_name(version, target, "deb"), f"palikoi-{version}-ubuntu-{deb_arch}.deb")
                self.assertEqual(asset_name(version, target, "rpm"), f"palikoi-{version}-fedora-{arch}.rpm")

    def test_distro_revisions_support_rebuilds_after_revision_two(self):
        self.assertEqual(positive_revision("3"), 3)
        with self.assertRaises(argparse.ArgumentTypeError):
            positive_revision("0")

    def test_windows_archive_uses_a_small_invocation_alias(self):
        version = "0.9.0-alpha.8"
        target = "x86_64-pc-windows-msvc"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = root / "package"
            binary = root / "palikoi.exe"
            binary.write_bytes(b"sample executable")
            with (
                patch("package_cli.platform.system", return_value="Windows"),
                patch("package_cli.platform.machine", return_value="AMD64"),
                patch("package_cli.binary_machine", return_value=0x8664),
                patch("package_cli.check_output", side_effect=(f"v{version}", "", f"Palikoi {version}", "a" * 40)),
            ):
                package(binary, target, output, ("archive",), 1)
            with zipfile.ZipFile(output / asset_name(version, target, "archive")) as archive:
                members = {Path(name).name: name for name in archive.namelist()}
                self.assertEqual([name for name in members if name.endswith(".exe")], ["palikoi.exe"])
                self.assertIn(b'"%~dp0palikoi.exe" %*', archive.read(members["mantlume.cmd"]))

    def test_arch_recipe_differentiates_upstream_tag_and_pkgver(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for version, pkgver in (("0.9.0-alpha.8", "0.9.0alpha.8"), ("0.9.0", "0.9.0")):
                with self.subTest(version=version):
                    archive = root / asset_name(version, "x86_64-unknown-linux-gnu", "archive")
                    archive.write_bytes(b"sample release archive")
                    output = root / version
                    generate(version, archive, None, output)
                    recipe = (output / "PKGBUILD").read_text(encoding="utf-8")
                    metadata = (output / ".SRCINFO").read_text(encoding="utf-8")
                    self.assertIn(f"\npkgver={pkgver}\n", recipe)
                    self.assertIn("/releases/download/v" + version + "/" + archive.name, recipe)
                    self.assertIn("\nepoch=1\n", recipe)
                    self.assertIn(f"\n\tpkgver = {pkgver}\n", metadata)
                    self.assertIn("\n\tepoch = 1\n", metadata)


class IHFCWorkbookTest(unittest.TestCase):
    def test_accepts_current_and_legacy_formats_with_source_checks(self):
        extract = {
            "format": "palikoi-workbook-extract/1",
            "source_sha256": WORKBOOK,
            "sheet": {"name": SHEET},
            "reader_warnings": [],
            "rows": [{"row": 5031, "cells": []}],
        }
        for edition in ("palikoi-workbook-extract/1", "mantlume-workbook-extract/1"):
            with self.subTest(edition=edition), patch(
                "prepare_ihfc_control.subprocess.check_output",
                return_value=json.dumps({**extract, "format": edition}).encode(),
            ) as read:
                self.assertEqual(extract_rows("paper", "IHFC.xlsx", 5031, 5031), extract["rows"])
                read.assert_called_once_with(
                    ["paper", "extract-workbook", "IHFC.xlsx", SHEET, "5031", "5031"], timeout=90,
                )
        for field, invalid in (
            ("format", "palikoi-workbook-extract/2"),
            ("source_sha256", "0" * 64),
            ("sheet", {"name": "different sheet"}),
            ("reader_warnings", ["missing cells"]),
        ):
            with self.subTest(field=field), patch(
                "prepare_ihfc_control.subprocess.check_output",
                return_value=json.dumps({**extract, field: invalid}).encode(),
            ):
                with self.assertRaisesRegex(ValueError, "failed the study source checks"):
                    extract_rows("paper", "IHFC.xlsx", 5031, 5031)


class MetabasiteGridTest(unittest.TestCase):
    def test_custom_axes_define_nodes_and_bound_preparation_work(self):
        grid = grid_axes((0.70, 0.02, 3), (760, 20, 5))
        nodes = grid_nodes(*custom_axes(grid))
        self.assertEqual(len(nodes), 15)
        self.assertEqual(nodes[0], (0.70, 760))
        self.assertAlmostEqual(nodes[-1][0], 0.74)
        self.assertEqual(nodes[-1][1], 840)
        for pressure, temperature in (
            ((0., .02, 3), (760, 20, 5)),
            ((.70, 0., 3), (760, 20, 5)),
            ((.70, 1e-24, 3), (760, 20, 5)),
            ((.70, 1e-12, 3), (760, 20, 5)),
            ((.70, .02, 65), (760, 20, 65)),
        ):
            with self.subTest(pressure=pressure, temperature=temperature), self.assertRaises(ValueError):
                custom_axes(grid_axes(pressure, temperature))


class MarkdownLinksTest(unittest.TestCase):
    def test_links_check_local_paths_and_github_heading_anchors(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            api = root / "API guide.md"
            api.write_text("# P–T output\n## Example\n## Example\n", encoding="utf-8")
            source = root / "README.md"
            source.write_text(
                "[Valid](<API guide.md#pt-output>)\n"
                "[Repeated heading](/API%20guide.md#example-1)\n"
                "[Bad heading](API%20guide.md#missing)\n"
                "[Old file](https://github.com/bnelabs/palikoi/blob/main/assets/removed.json)\n"
                "[Publisher](https://example.com/a.json)\n"
                "```markdown\n[Sample](another-missing.md)\n```\n",
                encoding="utf-8",
            )
            self.assertEqual(
                broken_links(root, [source]),
                [
                    "README.md:3 missing heading API%20guide.md#missing",
                    "README.md:4 missing path https://github.com/bnelabs/palikoi/blob/main/assets/removed.json",
                ],
            )


class ReferenceInstallationTest(unittest.TestCase):
    def test_install_checks_the_full_set_before_copying(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            destination = root / "installed"
            entries = {
                "first.json": (Path("assets/first.json"), sha256(b"first").hexdigest()),
                "second.json": (Path("assets/second.json"), sha256(b"second").hexdigest()),
            }
            source = root / "source"
            source.mkdir()
            (source / "first.json").write_bytes(b"first")
            (source / "second.json").write_bytes(b"tampered")
            errors = io.StringIO()
            with (
                patch("setup_reference_data.catalog", return_value=entries),
                patch("sys.argv", ["setup_reference_data", "install", str(source), "--destination", str(destination)]),
                redirect_stderr(errors),
            ):
                self.assertEqual(setup_reference_data(), 1)
            self.assertIn("second.json", errors.getvalue())
            self.assertFalse(destination.exists())
