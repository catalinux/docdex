"""Triage unjudged identifier searches locally without inferring relevance from zero hits."""
import argparse
from contextlib import nullcontext
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile

from c4_concurrency import load_requests
from checkout import digest
from compare_identifiers import REVISION


def pinned_files(repo):
    """Scan committed paths and bytes, independent of the current working tree."""
    archive = subprocess.check_output(["git", "archive", "--format=tar", REVISION], cwd=repo)
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:") as tree:
        for entry in tree:
            if entry.isdir():
                continue
            if not entry.isfile():
                raise ValueError("unexpected non-file in pinned corpus")
            with tree.extractfile(entry) as stream:
                yield entry.name.encode("utf-8"), stream.read()


def fold(data):
    return re.sub(rb"[^a-z0-9]", b"", data.lower())


def audit(samples, files):
    unjudged = {i: row["query"] for i, row in enumerate(samples, 1) if row["kind"] == "unjudged"}
    identifiers = {i: q.encode("ascii").lower() for i, q in unjudged.items()
                   if re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_]{4,}", q)
                   and ("_" in q or re.search("[a-z][A-Z]", q))}
    missing = set(identifiers)
    normalized = {i: fold(q) for i, q in identifiers.items()}
    review = set(normalized)
    count = 0
    for name, body in files:
        count += 1
        for data in (name, body):
            lower = data.lower()
            missing = {i for i in missing if identifiers[i] not in lower}
            if review:
                compact = fold(lower)
                review = {i for i in review if normalized[i] not in compact}
    if not count:
        raise ValueError("empty corpus")
    return {
        "files": count, "queries": len(samples), "unjudged": len(unjudged),
        "single_identifiers": len(identifiers), "no_literal_match": len(missing),
        "no_normalized_match": len(review),
    }, sorted(review)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--queries", required=True, help="Pinned private JSONL or - for stdin")
    parser.add_argument("--review-lines", action="store_true", help="Show candidate line numbers on a private terminal")
    args = parser.parse_args()
    if args.review_lines and not sys.stderr.isatty():
        parser.error("--review-lines needs an interactive terminal")
    with (nullcontext(sys.stdin) if args.queries == "-" else open(args.queries, encoding="utf8")) as lines:
        history = load_requests(lines)
    reference = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence/c4-history.json"
    baseline = json.loads(reference.read_bytes())
    if digest(history) != baseline["workload_digest"] or baseline["results"]["history"]["corpus"] != REVISION:
        parser.error("input differs from the pinned C4 history")
    counts, candidates = audit(history, pinned_files(args.repo))
    if args.review_lines:
        print("Review only, no labels assigned. JSONL lines:", *candidates, file=sys.stderr)
    print(json.dumps({"corpus": REVISION, "workload_digest": baseline["workload_digest"],
                      "counts": counts, "labels_changed": 0}, indent=2))


if __name__ == "__main__":
    main()
