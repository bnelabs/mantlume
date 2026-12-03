#!/usr/bin/env python3
"""Check repository-local Markdown paths and heading anchors without network access."""

from collections import Counter
from pathlib import Path
import re
import subprocess
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
HEADING = re.compile(r"^ {0,3}#{1,6}\s+(.+?)\s*#*\s*$")
INLINE_LINK = re.compile(r"\]\(\s*(?:<([^>]+)>|([^\s)]+))")
REFERENCE_LINK = re.compile(r"^ {0,3}\[[^]]+\]:\s*(?:<([^>]+)>|(\S+))")
CODE_SPAN = re.compile(r"(`+).*?\1")
GITHUB_ROOTS = ("/bnelabs/palikoi/blob/main/", "/bnelabs/palikoi/tree/main/")


def markdown_lines(path):
    fence = None
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        marker = FENCE.match(line)
        if marker:
            token, tail = marker.groups()
            if fence is None:
                fence = token
            elif token.startswith(fence) and not tail.strip():
                fence = None
        elif fence is None:
            yield number, line


def github_anchors(path):
    anchors = set()
    counts = Counter()
    for _, line in markdown_lines(path):
        heading = HEADING.match(line)
        if heading:
            title = re.sub(r"\[([^]]+)\]\([^)]*\)", r"\1", heading[1])
            slug = re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-")
            suffix = counts[slug]
            counts[slug] += 1
            anchor = f"{slug}-{suffix}" if suffix else slug
            while anchor in anchors:
                suffix += 1
                anchor = f"{slug}-{suffix}"
            anchors.add(anchor)
        anchors.update(re.findall(r"""<a\s+(?:id|name)=['"]([^'"]+)""", line))
    return anchors


def local_target(root, source, destination):
    url = urlsplit(destination)
    path = unquote(url.path)
    if url.netloc == "github.com" and path.startswith(GITHUB_ROOTS):
        prefix = next(prefix for prefix in GITHUB_ROOTS if path.startswith(prefix))
        target = root / path.removeprefix(prefix)
    elif url.netloc or url.scheme:
        return None
    elif not path:
        target = source
    elif path.startswith("/"):
        target = root / path.lstrip("/")
    else:
        target = source.parent / path
    return target.resolve(), unquote(url.fragment)


def broken_links(root, sources):
    anchors = {}
    errors = []
    for source in sources:
        for number, line in markdown_lines(source):
            for match in (*INLINE_LINK.finditer(CODE_SPAN.sub("", line)), *REFERENCE_LINK.finditer(line)):
                destination = match[1] or match[2]
                local = local_target(root, source, destination)
                if local is None:
                    continue
                target, fragment = local
                location = f"{source.relative_to(root)}:{number}"
                if not target.is_relative_to(root) or not target.exists():
                    errors.append(f"{location} missing path {destination}")
                elif fragment and target.suffix.lower() == ".md":
                    if target not in anchors:
                        anchors[target] = github_anchors(target)
                    if fragment not in anchors[target]:
                        errors.append(f"{location} missing heading {destination}")
    return errors


if __name__ == "__main__":
    listing = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z", "--", "*.md"], cwd=ROOT,
    )
    sources = [ROOT / name for name in listing.decode("utf-8").split("\0") if name]
    errors = broken_links(ROOT, sources)
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Checked links in {len(sources)} Markdown files.")
