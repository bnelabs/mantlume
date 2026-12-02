#!/usr/bin/env python3
"""Create a dated, reproducible bibliography shortlist from the OpenAlex index."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
from threading import Lock
from time import monotonic, sleep
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen


SUBFIELDS = {
    "1904": "Earth-Surface Processes",
    "1906": "Geochemistry and Petrology",
    "1907": "Geology",
    "1908": "Geophysics",
    "1911": "Paleontology",
    "1912": "Space and Planetary Science",
}
PAPER_LIMIT = 3
REQUEST_GATE = Lock()
next_request = 0.0
OBSERVATIONS = re.compile(
    r"geochem|geochron|whole.rock|zircon|isotop|u.pb\b|ar.ar\b|thermochron|"
    r"basalt|granitoid|andesite|rhyolite|element concentrations|meteorite|"
    r"spectromet|laser altimet|topograph|litholog|geologic(al)? map|mapping|stratigraph",
    re.IGNORECASE,
)
SYNTHESIS = re.compile(
    r"\breview\b|\bsynthesis\b|geochemical classification|geochemical discrimination|"
    r"implications for|\bmodel\b|\bmodels\b|\btheory\b",
    re.IGNORECASE,
)


def short(identifier):
    return identifier.rsplit("/", 1)[-1]


def query(entity, **parameters):
    global next_request
    if api_key := os.getenv("OPENALEX_API_KEY"):
        parameters["api_key"] = api_key
    url = f"https://api.openalex.org/{entity}?{urlencode(parameters)}"
    request = Request(url, headers={"User-Agent": "Palikoi literature screening/1"})
    for attempt in range(4):
        with REQUEST_GATE:
            sleep(max(0.0, next_request - monotonic()))
            next_request = monotonic() + 0.55
        try:
            with urlopen(request, timeout=25) as response:
                return json.load(response)["results"]
        except HTTPError as error:
            if error.code not in (429, 500, 502, 503, 504) or attempt == 3:
                raise
            retry_after = error.headers.get("Retry-After", "")
            wait = int(retry_after) if retry_after.isdecimal() else 2 ** (attempt + 1)
            with REQUEST_GATE:
                next_request = max(next_request, monotonic() + min(30, wait))
        except (ConnectionError, TimeoutError, URLError):
            if attempt == 3:
                raise
            with REQUEST_GATE:
                next_request = max(next_request, monotonic() + 2 ** (attempt + 1))


def author_topics(author):
    return [
        (short(topic["subfield"]["id"]), topic["count"])
        for topic in author.get("topics", [])
    ]


def shortlist(limit):
    authors = {}
    page = 1
    while True:
        batch = query(
            "authors",
            filter=f"topics.subfield.id:{'|'.join(SUBFIELDS)}",
            sort="cited_by_count:desc",
            per_page=200,
            page=page,
            select="id,orcid,display_name,cited_by_count,topics,last_known_institutions",
        )
        if not batch:
            if len(authors) < limit:
                raise ValueError(f"The indexed author list ended before {limit} matches.")
            break
        for author in batch:
            topics = author_topics(author)
            if topics and topics[0][0] in SUBFIELDS:
                authors[author["id"]] = author
        if len(authors) >= limit:
            boundary = sorted((author["cited_by_count"] for author in authors.values()), reverse=True)[limit - 1]
            if batch[-1]["cited_by_count"] < boundary:
                break
        page += 1
    return sorted(authors.values(), key=lambda author: (-author["cited_by_count"], author["id"]))[:limit]


def screen(author, cache=None):
    file = cache / f"{short(author['id'])}.json" if cache else None
    if file and file.is_file():
        papers = json.loads(file.read_text(encoding="utf-8"))
    else:
        papers = works(author)
        if file:
            file.write_text(json.dumps(papers, ensure_ascii=False), encoding="utf-8")
    return {
        "name": author["display_name"],
        "openalex": author["id"],
        "orcid": author["orcid"],
        "career_citations": author["cited_by_count"],
        "leading_topic_subfield": author["topics"][0]["subfield"]["display_name"],
        "indexed_institutions": [
            {key: institution.get(key) for key in ("display_name", "country_code", "ror")}
            for institution in author.get("last_known_institutions", [])
        ],
        "papers": papers,
    }


def works(author):
    papers = query(
        "works",
        filter=(
            f"author.id:{short(author['id'])},type:article,has_doi:true,"
            f"primary_topic.subfield.id:{'|'.join(sorted(SUBFIELDS))}"
        ),
        sort="cited_by_count:desc",
        per_page=PAPER_LIMIT,
        select="id,doi,title,publication_year,cited_by_count,primary_topic",
    )
    for paper in papers:
        title = paper["title"] or ""
        paper["subfield"] = paper.pop("primary_topic")["subfield"]["display_name"]
        if SYNTHESIS.search(title):
            paper["title_screen"] = "Review, interpretation or model indication"
        elif OBSERVATIONS.search(title):
            paper["title_screen"] = "Candidate for locating observations"
        else:
            paper["title_screen"] = "Requires subject review"
    return papers


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--count", type=int, default=500)
    parser.add_argument("--cache", type=Path, help="Fresh directory for resumable per-author searches from this snapshot.")
    args = parser.parse_args()
    if not 1 <= args.count <= 500:
        parser.error("Choose between 1 and 500 ranked profiles.")
    if args.cache:
        args.cache.mkdir(parents=True, exist_ok=True)
    ranking = args.cache / "ranking.json" if args.cache else None
    if ranking and ranking.is_file():
        authors = json.loads(ranking.read_text(encoding="utf-8"))
        if len(authors) != args.count:
            raise ValueError("Use a cache with the same requested author count.")
    else:
        authors = shortlist(args.count)
        if ranking:
            ranking.write_text(json.dumps(authors, ensure_ascii=False), encoding="utf-8")
    print(f"Ranked {len(authors)} eligible researcher profiles.", flush=True)
    with ThreadPoolExecutor(max_workers=5) as pool:
        screened = []
        for rank, author in enumerate(pool.map(lambda record: screen(record, args.cache), authors), 1):
            author["rank"] = rank
            screened.append(author)
            if rank % 100 == 0:
                print(f"Screened {rank} researcher profiles.", flush=True)
    result = {
        "retrieved_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "index": "https://openalex.org/",
        "subfields": SUBFIELDS,
        "eligibility": (
            "The author's leading indexed topic maps to one of the six selected Earth and planetary subfields."
        ),
        "ranking": "Total career citations in OpenAlex across disciplines, descending. Ties use OpenAlex author ID.",
        "paper_selection": (
            "Up to three most cited DOI-bearing articles in the six selected subfields "
            "per indexed author. The first pass classifies titles, with author and topic "
            "attribution as supplied by OpenAlex. Import observations only after checking "
            "the original paper or a documented primary data release."
        ),
        "authors": screened,
    }
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
