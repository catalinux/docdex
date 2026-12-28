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
import tempfile

from c4_concurrency import load_requests, search
from checkout import binary_digest, digest, indexed_paths
from compare_identifiers import REVISION
from daemon import serve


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


def replay_unjudged(binary, repo, history, paths_digest):
    """Compare response presence, without treating any response as a verdict."""
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
    if revision != REVISION or subprocess.check_output(
            ["git", "ls-files", "--others", "--exclude-standard"], cwd=repo):
        raise ValueError("use a clean checkout of the pinned revision")
    subprocess.run(["git", "diff", "--quiet", "HEAD"], cwd=repo, check=True)
    sha = binary_digest(binary)
    samples = [s for s in history if s["kind"] == "unjudged"]

    def presence(mode, **snapshot):
        with tempfile.TemporaryDirectory() as state:
            with serve(binary, repo, mode, state_root=Path(state), mcp_max_results=10, **snapshot) as client:
                if digest(sorted(set(indexed_paths(client)))) != paths_digest:
                    raise ValueError("indexed files differ from the pinned history")
                return [bool(search(client, sample)[0][1]) for sample in samples]

    with tempfile.TemporaryDirectory() as root:
        snapshot = Path(root) / "index"
        off = presence("off", save_index=snapshot)
        focused = presence("focused", restore_index=snapshot)
    if binary_digest(binary) != sha:
        raise ValueError("binary changed during replay")
    pairs = list(zip(off, focused, strict=True))
    return dict(binary_sha256=sha, paths_digest=paths_digest, cutoff=10,
                both_empty=pairs.count((False, False)), both_nonempty=pairs.count((True, True)),
                only_off_nonempty=pairs.count((True, False)),
                only_focused_nonempty=pairs.count((False, True)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--queries", required=True, help="Pinned private JSONL or - for stdin")
    parser.add_argument("--binary", type=Path, help="Compare off and focused on unjudged requests only")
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
    report = dict(corpus=REVISION, workload_digest=baseline["workload_digest"],
                  counts=counts, labels_changed=0)
    if args.binary:
        report["unjudged_replay"] = replay_unjudged(
            args.binary.resolve(strict=True), args.repo.resolve(strict=True), history,
            baseline["results"]["history"]["paths_digest"])
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
