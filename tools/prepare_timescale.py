#!/usr/bin/env python3
"""Prepare the Earth timescale from the pinned International Commission on Stratigraphy RDF."""

import argparse
import hashlib
import json
import re
from pathlib import Path

from rdflib import Graph, Namespace
from rdflib.namespace import OWL, SDO, SH, SKOS, TIME


REVISION = "6c565a046be6b2e8e9a9a7c59251e8c4991bd1af"
SOURCE_SHA256 = "49fce7c76c968530c96f656f3aafd8b01774b740ab794d812f8d1f0a4b6b00df"
SCHEME = Namespace("https://data.stratigraphy.org/def/")
DATA = Namespace("https://data.stratigraphy.org/data/gts/")
GTS = Namespace("http://resource.geosciml.org/ontology/timescale/gts#")


def local_id(iri):
    return str(iri).rsplit("/", 1)[-1]


def numeric_boundary(graph, term):
    boundary = {"age_ma": float(graph.value(term, DATA.inMYA))}
    if margin := graph.value(term, SDO.marginOfError):
        boundary["margin_ma"] = float(margin)
    if note := graph.value(term, SKOS.note):
        boundary["note"] = str(note)
    return boundary


def prepare(source, output):
    contents = source.read_bytes()
    if hashlib.sha256(contents).hexdigest() != SOURCE_SHA256:
        raise ValueError("The source does not match the pinned ICS chart revision.")
    graph = Graph().parse(data=contents, format="turtle")
    units = []
    for concept, rank in sorted(graph.subject_objects(GTS.rank), key=lambda row: graph.value(row[0], SH.order)):
        identifier = local_id(concept)
        names = [v for v in graph.objects(concept, SKOS.prefLabel) if v.language == "en"]
        # The chart uses English positional concept IDs for units without label triples.
        if not names and re.fullmatch(r"(Lower|Middle|Upper)[A-Z][a-z]+", identifier):
            names = [re.sub(r"(Lower|Middle|Upper)(.+)", r"\1 \2", identifier)]
        name, = names
        parent = graph.value(concept, SKOS.broader, any=False)
        unit = {
            "id": identifier,
            "name": str(name),
            "rank": local_id(rank),
            "color": str(graph.value(concept, SDO.color)),
            "older": numeric_boundary(graph, graph.value(concept, TIME.hasBeginning)),
            "younger": numeric_boundary(graph, graph.value(concept, TIME.hasEnd)),
        }
        if parent is not None:
            unit["parent"] = local_id(parent)
        if graph.value(concept, GTS.ratifiedGSSP):
            unit["ratified_lower_boundary"] = "GSSP"
        if graph.value(concept, GTS.ratifiedGSSA):
            unit["ratified_lower_boundary"] = "GSSA"
        units.append(unit)

    source_record = {
        "publisher": "International Commission on Stratigraphy",
        "edition": str(graph.value(SCHEME.chart, OWL.versionInfo)),
        "chart_url": "https://stratigraphy.org/chart/",
        "rdf_url": f"https://raw.githubusercontent.com/i-c-stratigraphy/chart/{REVISION}/chart.ttl",
        "rdf_sha256": SOURCE_SHA256,
        "license": "CC BY 4.0",
        "license_url": "https://creativecommons.org/licenses/by/4.0/",
        "citation_doi": "10.18814/epiiugs/2025/025001",
    }
    header = json.dumps({"format": "mantlume-earth-timescale/1", "source": source_record}, ensure_ascii=False, indent=2)
    rows = ",\n".join("    " + json.dumps(unit, ensure_ascii=False, separators=(",", ":")) for unit in units)
    output.write_text(header[:-2] + ',\n  "units": [\n' + rows + "\n  ]\n}\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ics_rdf", type=Path)
    parser.add_argument("output_json", type=Path)
    options = parser.parse_args()
    prepare(options.ics_rdf, options.output_json)
