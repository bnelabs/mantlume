#!/usr/bin/env python3
"""Check manuscripts against the released project controls."""

import argparse
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from validate_project_replay import CONTROLS, read_json, sha256

MATH = {"m": "http://schemas.openxmlformats.org/officeDocument/2006/math"}
WORD = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}


def validate(core, paper, controls, output):
    output.mkdir()
    results = {}
    for version, name, pack in CONTROLS:
        source = controls / version / f"{name}.json"
        assets = controls / version / pack
        label = f"{version}-{name}"
        evidence = output / f"{label}.json"
        target = output / label
        environment = {**os.environ, "PALIKOI_ATLAS_PACKS": str(assets)}
        subprocess.run([core, "project", "export-paper", source, evidence], check=True, env=environment)
        subprocess.run([paper, evidence, target], check=True)
        receipt = read_json(target / "manifest.json")
        data = read_json(evidence)
        assert data["format"] in {"palikoi-paper-evidence/1", "mantlume-paper-evidence/1"}
        assert receipt["format"] in {"palikoi-paper-bundle/1", "mantlume-paper-bundle/1"}
        assert receipt["ai_draft"] is None and receipt["pack_pins"] == data["project"]["pack_pins"]
        assert receipt["pinned_project_canonical_sha256"] == data["pinned_project_canonical_sha256"]
        for path, digest in receipt["files_sha256"].items():
            assert sha256(target / path) == digest, path
        assert read_json(target / "project.json") == data["project"]
        assert read_json(target / "references.json") == data["references"]
        draft = read_json(target / "manuscript.json")
        area = read_json(target / "study-area.json")
        assert draft["format"] in {"palikoi-manuscript/1", "mantlume-manuscript/1"}
        assert draft["project_sha256"] == data["pinned_project_canonical_sha256"]
        assert draft["study_area_sha256"] == data["study_area_sha256"]
        assert area == data["study_area"] and area["radius_km"] == 25
        assert area["layers"] and all(row["layer_sha256"] for row in area["layers"])
        citations = read_json(target / "citations.json")
        assert citations["style"] == "Cite Them Right Harvard"
        assert citations["records"] == draft["references"]
        pdf = (target / "paper.pdf").read_bytes()
        assert pdf.startswith(b"%PDF-") and b"startxref" in pdf[-96:] and pdf.rstrip().endswith(b"%%EOF")
        assert read_json(source)["assay"] == data["project"]["assay"]
        if "terrain" in data["project"]:
            assert read_json(source)["terrain"] == data["project"]["terrain"]
        with ZipFile(target / "paper.docx") as file:
            xml = ET.fromstring(file.read("word/document.xml"))
            paragraphs = ["".join(node.text or "" for node in para.findall(".//w:t", WORD))
                          for para in xml.findall(".//w:p", WORD)]
            assert "References" in paragraphs and "[[" not in "\n".join(paragraphs)
            assert xml.findall(".//w:tbl", WORD)
            assert len(xml.findall(".//m:oMath", MATH)) == len(data["equations"])
            assert all(len(operand) for operand in xml.findall(".//m:nary/m:e", MATH))
            media = [name for name in file.namelist() if name.startswith("word/media/")]
            figures = [para for para in xml.findall(".//w:p", WORD) if para.find(".//w:drawing", WORD) is not None]
            assert len(figures) == len(media)
            for index, para in enumerate(figures, 1):
                caption = "".join(node.text or "" for node in para.findall(".//w:t", WORD))
                assert caption.startswith(f"Figure {index}.")
                assert para.find("./w:pPr/w:keepLines", WORD) is not None
        tex = (target / "paper.tex").read_text()
        for equation in data["equations"]:
            assert f'\\[{equation["latex"]}\\]' in tex
        svgs = sorted(target.glob("figure-*.svg"))
        assert len(svgs) == len(media) >= 2
        tex_figures = tex.split(r"\begin{minipage}{\linewidth}")[1:]
        assert len(tex_figures) == len(svgs)
        assert not re.search(r"(?:PALIKOI|MANTLUME)(?:GRAPHIC\d+(?:BEGIN|END)|MATH\d+END)", tex)
        for index, figure in enumerate(tex_figures, 1):
            assert f"Figure {index}." in figure.split(r"\end{minipage}", 1)[0]
        for svg in svgs:
            assert ET.parse(svg).getroot().tag == "{http://www.w3.org/2000/svg}svg"
            png = svg.with_suffix(".png")
            assert f"{{{png.name}}}" in tex
            raw = png.read_bytes()
            assert raw[:8] == b"\x89PNG\r\n\x1a\n" and struct.unpack(">II", raw[16:24])[0] == 1800
        modeled_path = data["project"]["simulation"]["format"] in {
            "mantlume-metapelite-path-result/1", "mantlume-coupled-transect-result/1",
        }
        assert (target / "pressure-temperature.gif").is_file() == modeled_path
        for key, table in data["tables"].items():
            assert (target / f"{key}.csv").read_bytes() == table.encode("utf-8")
        results[label] = {
            "equations": len(data["equations"]), "figures": len(svgs),
            "references": len(data["references"]), "csv_tables": sorted(data["tables"]),
            "project_sha256": receipt["pinned_project_canonical_sha256"],
            "study_area_sha256": draft["study_area_sha256"], "study_layers": len(area["layers"]),
            "word_sha256": sha256(target / "paper.docx"), "pdf_sha256": sha256(target / "paper.pdf"),
        }
    (output / "paper-verification.json").write_text(json.dumps(results, indent=2) + "\n")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("palikoi", "palikoi_paper", "published_control_folder", "new_output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    validate(args.palikoi, args.palikoi_paper, args.published_control_folder, args.new_output)
