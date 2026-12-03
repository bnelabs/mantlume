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
from prepare_emulator_sweep import (
    benchmark as emulator_benchmark,
    fit_v2 as emulator_fit_v2,
    is_out_of_domain as emulator_is_ood,
    normalized as emulator_normalized,
)
from calibrate_georoc_emulator import combine as emulator_combine
from prepare_ihfc_control import SHEET, WORKBOOK, extract_rows
from prepare_metabasite_equilibria import custom_axes, grid_axes, grid_nodes
from setup_reference_data import main as setup_reference_data
from verify_research_release import verify_round3_offline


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


class EmulatorV2CalibrationTest(unittest.TestCase):
    def test_v2_hydrous_redox_emulator_tightens_band_and_blocks_specimen_leakage(self):
        import random

        rng = random.Random(2026)
        oxides = ["SiO2", "Al2O3", "FeO", "O", "H2O"]
        phases = ["ol", "liq"]
        input_order = ["pressure_gpa", "temperature_c", *oxides, "fe3_fraction"]

        def make_rows(prefix, start_id, count):
            rows = []
            for idx in range(count):
                sid = f"{prefix}-{start_id + idx}"
                dry_si = 0.50 + 0.08 * (idx / max(count - 1, 1))
                dry_al = 0.16 + 0.04 * ((idx % 3) - 1)
                dry_fe = 0.34 - (dry_si - 0.50) - (dry_al - 0.16)
                for _ in range(4):
                    p = rng.uniform(0.1, 0.8)
                    t = rng.uniform(950.0, 1250.0)
                    h2o = rng.uniform(0.01, 0.07)
                    fe3 = rng.uniform(0.05, 0.45)
                    o_wt = 0.01 * fe3
                    scale = 1.0 - h2o - o_wt
                    sio2, al2o3, feo = dry_si * scale, dry_al * scale, dry_fe * scale
                    melt_frac = min(0.95, max(0.05, 0.25 + 0.55 * (t - 950.0) / 300.0 + 1.8 * h2o - 0.15 * fe3))
                    liq_si = sio2 * (0.4 + 0.5 * melt_frac)
                    ol_si = sio2 - liq_si
                    liq_al = al2o3 * (0.4 + 0.5 * melt_frac)
                    ol_al = al2o3 - liq_al
                    liq_fe = feo * melt_frac
                    ol_fe = feo - liq_fe
                    liq_o = o_wt * melt_frac
                    ol_o = o_wt - liq_o
                    targets = [
                        ol_si, ol_al, ol_fe, ol_o, 0.0, 1.0,
                        liq_si, liq_al, liq_fe, liq_o, h2o, 1.0,
                    ]
                    rows.append({
                        "specimen": sid,
                        "source": "synthetic hydrous-redox test",
                        "input": [p, t, sio2, al2o3, feo, o_wt, h2o, fe3],
                        "targets": targets,
                    })
            return rows

        dataset = {
            "format": "palikoi-emulator-dataset/1",
            "exact_engine_version": "0.9.0-alpha.8",
            "exact_binary_sha256": "0" * 64,
            "calibration_sha256": "a" * 64,
            "seed": 42,
            "input_order": input_order,
            "pressure_gpa": [0.1, 0.8],
            "temperature_c": [950.0, 1250.0],
            "h2o_wt_percent_range": [1.0, 7.0],
            "fe3_fraction_range": [0.05, 0.45],
            "phases": phases,
            "splits": {
                "train": make_rows("TR", 0, 14),
                "calibration": make_rows("CA", 0, 11),
                "test": make_rows("TE", 0, 10),
            },
        }
        weights = emulator_fit_v2(dataset, epochs=60, hidden_sizes=(24, 16), nominal=0.90, phase_mode_loss=0.10)
        report = emulator_benchmark(dataset, weights)
        self.assertEqual(weights["format"], "palikoi-emulator-weights/2")
        self.assertGreaterEqual(report["empirical_simultaneous_coverage_by_specimen"], 0.90)
        self.assertLess(report["max_phase_fraction_conformal_half_width"], 0.08)

        # Out-of-domain Mahalanobis & convex-hull check
        ood_feat = list(dataset["splits"]["test"][0]["input"])
        ood_feat[-2] = 0.25  # extreme H2O outside hull & Mahalanobis
        self.assertTrue(emulator_is_ood(emulator_normalized(ood_feat, weights), ood_feat, weights))

        # Dry-oxide specimen-disjointness gate must reject a dry bulk match even with different H2O/O
        dup_supp = json.loads(json.dumps(dataset))
        for rows in dup_supp["splits"].values():
            for row in rows:
                row["specimen"] = "NEW-" + row["specimen"]
                row["input"][-2] = 0.02
                row["input"][-1] = 0.22
        with self.assertRaisesRegex(ValueError, "repeats a bulk assay"):
            emulator_combine(dataset, dup_supp)


class ReleaseVerifierOfflineTest(unittest.TestCase):
    def test_round3_offline_verifier_cleans_temp_workspace_and_checks_bundle_verify(self):
        with tempfile.TemporaryDirectory() as td:
            fake_bin = Path(td) / "palikoi"
            fake_bin.write_text("", encoding="utf-8")

            def fake_check_output(cmd, **kwargs):
                args = [str(c) for c in cmd]
                if "--version" in args:
                    return "Palikoi 0.9.0-alpha.8\n"
                if args[1:3] == ["bundle", "verify"]:
                    return json.dumps({"format": "palikoi-bundle-verification/1", "status": "verified"})
                raise AssertionError(f"unexpected check_output: {args}")

            def fake_run(cmd, **kwargs):
                args = [str(c) for c in cmd]
                if args[1:3] == ["study", "export-paper"]:
                    Path(args[-1]).write_text(json.dumps({"format": "palikoi-analysis-evidence/1"}), encoding="utf-8")
                    return subprocess.CompletedProcess(args, 0)
                if args[1:3] == ["project", "export-viewer"]:
                    Path(args[-1]).write_text("<html>Content-Security-Policy palikoi-implicit-3d/1</html>", encoding="utf-8")
                    return subprocess.CompletedProcess(args, 0)
                if args[1:3] == ["bundle", "verify"]:
                    return subprocess.CompletedProcess(
                        args, 1, stdout=json.dumps({"format": "palikoi-bundle-verification/1", "status": "failed"}), stderr=""
                    )
                fmt_map = {
                    ("ingest", "coordinates"): "palikoi-coordinate-conversion/1",
                    ("uq", "nested"): "palikoi-nested-sampling/1",
                    ("structural", "fabric"): "palikoi-structural-fabric/1",
                    ("isotopes", "isochron"): "palikoi-york-isochron/1",
                    ("seismology", "moment-tensor"): "palikoi-moment-tensor/1",
                    ("aqueous", "flow-2d"): "palikoi-groundwater-flow-2d/1",
                    ("section", "implicit-3d"): "palikoi-implicit-3d/1",
                    ("research", "audit-consistency"): "palikoi-consistency-audit/1",
                }
                fmt = fmt_map[(args[1], args[2])]
                Path(args[-1]).write_text(json.dumps({"format": fmt, "result": {}}), encoding="utf-8")
                return subprocess.CompletedProcess(args, 0)

            import subprocess
            with (
                patch("verify_research_release.subprocess.check_output", side_effect=fake_check_output),
                patch("verify_research_release.subprocess.run", side_effect=fake_run),
            ):
                report = verify_round3_offline(fake_bin)
            self.assertEqual(report["status"], "verified")
            self.assertTrue(report["tamper_rejected"])
