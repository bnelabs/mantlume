#!/usr/bin/env python3
"""Join indexed papers to DataCite datasets through explicit, directional DOI relationships."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import json
from pathlib import Path
import re
from time import sleep
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

DATASET_RELATIONS = {
    "IsSupplementTo", "IsSourceOf", "IsDescribedBy", "IsDocumentedBy", "IsDerivedFrom"
}
DOI = re.compile(r"10\.\d{4,9}/\S+$", re.IGNORECASE)
API = "https://api.datacite.org/dois"
MAX_BATCH = 22


def doi(identifier):
    value = identifier.removeprefix("https://doi.org/").removeprefix("http://doi.org/")
    return value.lower() if DOI.fullmatch(value) else ""


def request(url):
    for attempt in range(4):
        try:
            with urlopen(Request(url, headers={"User-Agent": "Palikoi bibliography/1"}), timeout=30) as response:
                return json.load(response)
        except HTTPError as error:
            if error.code not in {429, 500, 502, 503, 504} or attempt == 3:
                raise
            sleep(2 ** (attempt + 1))
        except (ConnectionError, TimeoutError, URLError):
            if attempt == 3:
                raise
            sleep(2 ** (attempt + 1))


def batch_links(papers):
    escaped = (paper.replace("\\", "\\\\").replace('"', '\\"') for paper in papers)
    quoted = ' OR '.join(f'relatedIdentifiers.relatedIdentifier:"{paper}"' for paper in escaped)
    query = f"types.resourceTypeGeneral:Dataset AND ({quoted})"
    url = API + "?" + urlencode({"query": query, "page[size]": 80})
    results = []
    while url:
        response = request(url)
        results.extend(link["attributes"] for link in response["data"])
        url = response.get("links", {}).get("next")
        if url and not url.startswith(API + "?"):
            raise ValueError("Unexpected DataCite pagination endpoint.")
    return results


def rights_scope(terms):
    values = {(item.get("rightsIdentifier") or "").lower() for item in terms}
    links = {(item.get("rightsUri") or "").lower() for item in terms}
    unambiguous = {"cc0-1.0", "cc-by-4.0", "cc-by-3.0", "cc-by-sa-4.0"}
    open_links = {
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://creativecommons.org/licenses/by/3.0/",
        "https://creativecommons.org/licenses/by-sa/4.0/",
    }
    if any(any(flag in (item.get("rights") or "").lower()
               for flag in ("noncommercial", "non-commercial", "no derivatives", "all rights reserved"))
           for item in terms):
        return "Restricted terms reported by the repository"
    if values & unambiguous or links & open_links:
        return "Open licence reported by the repository. Review the file and source terms before redistribution."
    return "Dataset file terms require verification"


def scan(screen):
    records = {}
    known = sorted({key for author in screen["authors"] for item in author["papers"] if (key := doi(item["doi"]))})
    wanted = set(known)
    batches = [known[i:i + MAX_BATCH] for i in range(0, len(known), MAX_BATCH)]
    with ThreadPoolExecutor(max_workers=3) as pool:
        for index, matches in enumerate(pool.map(batch_links, batches), 1):
            for item in matches:
                identifier = doi(item.get("doi") or "")
                if not identifier or item.get("types", {}).get("resourceTypeGeneral") != "Dataset":
                    continue
                links = {
                    (paper, relation["relationType"])
                    for relation in item.get("relatedIdentifiers", [])
                    if relation.get("relatedIdentifierType") == "DOI"
                    and relation.get("relationType") in DATASET_RELATIONS
                    and (paper := doi(relation.get("relatedIdentifier") or "")) in wanted
                }
                if not links:
                    continue
                names = [row.get("name") for row in item.get("creators", []) if row.get("name")]
                terms = item.get("rightsList") or []
                records[identifier] = {
                    "doi": f"https://doi.org/{identifier}",
                    "title": next(iter(item.get("titles") or []), {}).get("title") or identifier,
                    "creators": names[:16],
                    "creator_count": len(names),
                    "publisher": item.get("publisher"),
                    "publication_year": item.get("publicationYear"),
                    "version": item.get("version"),
                    "formats": item.get("formats", []),
                    "size": item.get("sizes", []),
                    "rights": terms,
                    "reuse_status": rights_scope(terms),
                    "paper_links": [{"paper_doi": f"https://doi.org/{paper}", "relationship": role}
                                    for paper, role in sorted(links)],
                    "model_status": "Publisher dataset link. Scientific model use requires a verified input or benchmark.",
                }
            if index % 10 == 0:
                print(f"DataCite checked {index} of {len(batches)} query groups.", flush=True)
    return {
        "retrieved_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "index": API,
        "papers_queried": len(known),
        "method": "Exact article DOI in the dataset record and a specified data-to-paper relationship. Repository licence metadata is recorded; files are acquired only when a dataset is selected or reproduced.",
        "datasets": [records[key] for key in sorted(records)],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("screen", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    screen = json.loads(args.screen.read_text(encoding="utf-8"))
    results = scan(screen)
    with args.output.open("x", encoding="utf-8") as file:
        json.dump(results, file, ensure_ascii=False, indent=2)
        file.write("\n")
    print(f"Verified {len(results['datasets'])} metadata links to datasets.", flush=True)


if __name__ == "__main__":
    main()
