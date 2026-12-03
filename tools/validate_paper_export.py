#!/usr/bin/env python3
"""Check manuscripts against the released project controls."""

import argparse
from hashlib import sha256 as digest_bytes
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
SVG = "{http://www.w3.org/2000/svg}svg"
STYLES = {
    "harvard": "Cite Them Right Harvard",
    "agu": "AGU author–date",
    "gsa": "GSA author–date",
    "nature": "Nature numbered",
    "elsevier": "Elsevier author–date",
}


def check_citations(target, style):
    citations = read_json(target / "citations.json")
    assert citations["style"] == STYLES[style]
    ids = [entry["id"] for entry in citations["records"]]
    assert len(ids) == len(set(ids))
    csl = read_json(target / "references.csl.json")
    assert [entry["id"] for entry in csl] == ids
    assert all(entry["type"] and entry["title"] for entry in csl)
    ris = (target / "references.ris").read_text()
    assert re.findall(r"^ID  - (.+)$", ris, re.MULTILINE) == ids
    assert len(re.findall(r"^TY  - ", ris, re.MULTILINE)) == len(ids)
    assert len(re.findall(r"^ER  - *$", ris, re.MULTILINE)) == len(ids)
    bib = (target / "references.bib").read_text()
    assert re.findall(r"^@\w+\{([^,]+),$", bib, re.MULTILINE) == ids
    balance = 0
    for char in re.sub(r"\\[{}]", "", bib):
        if char == "{":
            balance += 1
        elif char == "}":
            balance -= 1
            assert balance >= 0
    assert balance == 0
    return citations


def check_figure(svg):
    assert ET.parse(svg).getroot().tag == SVG
    pdf = svg.with_suffix(".pdf").read_bytes()
    assert pdf.startswith(b"%PDF-1.5") and pdf.rstrip().endswith(b"%%EOF")
    assert not re.search(rb"/Subtype\s*/Image\b", pdf), f"{svg.stem} was rasterized"
    png = svg.with_suffix(".png")
    raw = png.read_bytes()
    assert raw[:8] == b"\x89PNG\r\n\x1a\n"
    width, height = struct.unpack(">II", raw[16:24])
    assert width == 1800 and height > 0
    position = 8
    while position + 12 <= len(raw):
        size, name = struct.unpack_from(">I4s", raw, position)
        if name == b"pHYs":
            assert size == 9 and struct.unpack_from(">IIB", raw, position + 8) == (11811, 11811, 1)
            return
        position += size + 12
    raise AssertionError(f"{png} has no 300 DPI resolution record")


def check_analysis_bundle(target, evidence, expected_format, style, min_figures):
    data = read_json(evidence)
    receipt = read_json(target / "manifest.json")
    manuscript = read_json(target / "manuscript.json")
    assert data["format"] == "palikoi-analysis-evidence/1"
    assert receipt["ai_draft"] is None and receipt["format"] == "palikoi-paper-bundle/1"
    assert (target / "evidence.json").read_bytes() == evidence.read_bytes()
    analysis = target / "analysis.json"
    assert read_json(analysis) == data["analysis"]
    assert data["analysis"]["format"] == expected_format
    pin = data["analysis_sha256"]
    assert digest_bytes(analysis.read_bytes().removesuffix(b"\n")).hexdigest() == pin
    assert pin == manuscript["analysis_sha256"] == receipt["analysis_sha256"]
    for path, digest in receipt["files_sha256"].items():
        assert sha256(target / path) == digest, path
    citations = check_citations(target, style)
    assert citations["records"] == manuscript["references"]
    figures = sorted(target.glob("figure-*.svg"))
    assert len(figures) >= min_figures
    for figure in figures:
        check_figure(figure)
    with ZipFile(target / "paper.docx") as bundle:
        document = ET.fromstring(bundle.read("word/document.xml"))
        paragraphs = "\n".join(node.text or "" for node in document.findall(".//w:t", WORD))
        assert "[[" not in paragraphs and "References" in paragraphs and "reproducibility" in paragraphs.lower()
        assert len(document.findall(".//w:drawing", WORD)) == len(figures)
    pdf = (target / "paper.pdf").read_bytes()
    assert pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")
    tex = (target / "paper.tex").read_text()
    assert r"\begin{document}" in tex
    for figure in figures:
        assert f"{{{figure.with_suffix('.pdf').name}}}" in tex
    return {"analysis_sha256": pin, "figures": len(figures), "citation_style": style,
            "word_sha256": sha256(target / "paper.docx"), "pdf_sha256": sha256(target / "paper.pdf")}


def validate(core, paper, controls, output, west_buchan=None, analysis_controls=False,
             section_terrain=None):
    output.mkdir()
    results = {}
    project_cases = [(f"{version}-{name}", controls / version / f"{name}.json",
                      (controls / version / pack,)) for version, name, pack in CONTROLS]
    if west_buchan:
        project_cases.append(("west-buchan", west_buchan / "buchan-kinnairdy-project.json",
                              (west_buchan / "earth-uk-bgs-625k", west_buchan / "earth-uk-buchan-observations")))
    for label, source, assets in project_cases:
        evidence = output / f"{label}.json"
        target = output / label
        environment = {**os.environ, "PALIKOI_ATLAS_PACKS": os.pathsep.join(map(str, assets))}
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
        citations = check_citations(target, "harvard")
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
        assert not re.search(r"(?:PALIKOI|MANTLUME)(?:GRAPHIC\d+(?:BEGIN|END)|(?:MATH|URL)\d+END)", tex)
        for index, figure in enumerate(tex_figures, 1):
            assert f"Figure {index}." in figure.split(r"\end{minipage}", 1)[0]
        for svg in svgs:
            check_figure(svg)
            assert f"{{{svg.with_suffix('.pdf').name}}}" in tex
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
    if analysis_controls:
        examples = Path(__file__).resolve().parents[1] / "examples"
        cases = [
            ("iodp313", ("stratigraphy", "backstrip"), "iodp313-m0027a-backstrip.json",
             "palikoi-basin-backstripping/1", ("harvard",)),
            ("geochronology", ("geochron", "weighted"), "geochron-weighted.json",
             "geochronology-weighted-mean/v1", tuple(STYLES)),
        ]
        for label, command, example, expected, styles in cases:
            receipt = output / f"{label}-result.json"
            evidence = output / f"{label}-evidence.json"
            environment = {**os.environ, "PALIKOI_ATLAS_PACKS": ""}
            with receipt.open("wb") as stream:
                subprocess.run([core, *command, examples / example], stdout=stream,
                               check=True, env=environment)
            subprocess.run([core, "study", "export-paper", receipt, evidence], check=True, env=environment)
            for style in styles:
                name = f"{label}-{style}"
                target = output / name
                subprocess.run([paper, evidence, target, "--citation-style", style], check=True)
                results[name] = check_analysis_bundle(target, evidence, expected, style, 1)
    if section_terrain is not None:
        holes = output / "iodp313-source-pack"
        subprocess.run([core, "atlas", "install-iodp313", holes], stdout=subprocess.DEVNULL, check=True)
        environment = {**os.environ, "PALIKOI_ATLAS_PACKS": os.pathsep.join(map(str, (section_terrain, holes)))}
        request = output / "iodp313-section-request.json"
        request.write_text(json.dumps({
            "body": "Earth", "samples": 81, "borehole_swath_m": 1800,
            "start": {"latitude": 39.66, "longitude": -73.665},
            "end": {"latitude": 39.49, "longitude": -73.365},
            "terrain": {"pack": "earth-relief-etopo2", "version": "1.0.0", "layer": "etopo2-elevation"},
            "borehole_layers": [
                {"pack": "earth-iodp313-new-jersey", "version": "1.0.0", "layer": "borehole-logs"},
            ],
        }) + "\n")
        section = output / "iodp313-section-result.json"
        evidence = output / "iodp313-section-evidence.json"
        with section.open("wb") as stream:
            subprocess.run([core, "section", "build", request], stdout=stream,
                           check=True, env=environment)
        subprocess.run([core, "study", "export-paper", section, evidence], check=True, env=environment)
        target = output / "iodp313-section"
        subprocess.run([paper, evidence, target], check=True)
        results["iodp313-section"] = check_analysis_bundle(
            target, evidence, "crustal-cross-section-2d/v1", "harvard", 1,
        )
        graphic = (target / "figure-1.svg").read_text()
        assert all(label in graphic for label in ("313-M0027A", "313-M0028A", "313-M0029A", "VE ="))
        assert "https://doi.org/10.1594/PANGAEA.753971" in (target / "references.bib").read_text()
    (output / "paper-verification.json").write_text(json.dumps(results, indent=2) + "\n")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("palikoi", "palikoi_paper", "published_control_folder", "new_output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--west-buchan", type=Path, help="published West Buchan project and both packs")
    parser.add_argument("--analysis-controls", action="store_true", help="IODP 313 and five geochronology styles")
    parser.add_argument("--section-terrain", type=Path, help="ETOPO2 pack for the IODP 313 core-recovery figure")
    args = parser.parse_args()
    validate(args.palikoi, args.palikoi_paper, args.published_control_folder, args.new_output,
             args.west_buchan, args.analysis_controls, args.section_terrain)
