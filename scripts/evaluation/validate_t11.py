"""Check watcher-free reconciliation reports emitted by src/index/content.rs."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
from uuid import UUID


TERMS = ("alpha", "bravo", "gamma")
PHASES = ("initial", "reconciled", "verified_batch", "deleted", "reopened")
REVISION = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})")
SHA256 = re.compile(r"[0-9a-f]{64}")


def validate(report, platform):
    if not isinstance(report, dict) or report.get("platform") != platform:
        raise ValueError(f"{platform}: wrong or missing platform")
    if (report.get("watcher") is not False or report.get("mtime_preserved") is not True
            or report.get("path") != "one.rs" or type(report.get("bytes")) is not int
            or report["bytes"] != len(b"pub fn alpha() {}")):
        raise ValueError(f"{platform}: unexpected watcher, timestamp or fixture metadata")
    steps = report.get("steps")
    if not isinstance(steps, list) or len(steps) != len(PHASES):
        raise ValueError(f"{platform}: expected five snapshots")
    generations = []
    for phase, term, step in zip(PHASES, (*TERMS, None, None), steps, strict=True):
        if not isinstance(step, dict) or step.get("phase") != phase:
            raise ValueError(f"{platform}: expected {phase}")
        generation = step.get("generation")
        try:
            parsed = UUID(str(generation))
        except ValueError:
            raise ValueError(f"{platform}/{phase}: invalid generation") from None
        if parsed.version != 4 or str(parsed) != generation:
            raise ValueError(f"{platform}/{phase}: expected a UUIDv4 generation")
        if phase == "reopened":
            if generation != generations[-1]:
                raise ValueError(f"{platform}: generation changed on reopen")
        elif generation in generations:
            raise ValueError(f"{platform}/{phase}: reused generation")
        generations.append(generation)
        expected = sha256(f"pub fn {term}() {{}}".encode()).hexdigest() if term else None
        if "sha256" not in step or step["sha256"] != expected:
            raise ValueError(f"{platform}/{phase}: wrong or missing digest")
        if type(step.get("documents")) is not int or step["documents"] != int(term is not None):
            raise ValueError(f"{platform}/{phase}: wrong document count")
        if step.get("results") != {key: ["one.rs"] if key == term else [] for key in TERMS}:
            raise ValueError(f"{platform}/{phase}: stale or missing search results")
    return set(generations)


def validate_revision_manifest(path, reports):
    """Bind selected report paths to explicit, identical Git revisions.

    The report format predates revision metadata, so the manifest is kept as a
    separate evidence file. It must name every selected platform and use the
    exact report path supplied to this invocation.
    """
    try:
        manifest = json.loads(path.read_text(encoding="utf8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"invalid revision manifest: {error}") from error
    entries = manifest.get("reports") if isinstance(manifest, dict) else None
    if not isinstance(entries, dict):
        raise ValueError("revision manifest requires a reports object")
    revisions = set()
    verified = {}
    manifest_root = path.parent.resolve()
    for platform, report_path in reports.items():
        entry = entries.get(platform)
        if not isinstance(entry, dict) or not isinstance(entry.get("path"), str):
            raise ValueError(f"revision manifest missing {platform} path")
        expected_path = (manifest_root / entry["path"]).resolve()
        if expected_path != report_path.resolve():
            raise ValueError(f"revision manifest path mismatch for {platform}")
        revision = entry.get("revision")
        if not isinstance(revision, str) or not REVISION.fullmatch(revision):
            raise ValueError(f"revision manifest has invalid {platform} revision")
        digest = entry.get("sha256")
        if not isinstance(digest, str) or not SHA256.fullmatch(digest):
            raise ValueError(f"revision manifest has invalid {platform} sha256")
        try:
            raw = report_path.read_bytes()
        except OSError as error:
            raise ValueError(f"cannot read {platform} report for sha256: {error}") from error
        if sha256(raw).hexdigest() != digest:
            raise ValueError(f"revision manifest sha256 mismatch for {platform}")
        verified[platform] = raw
        revisions.add(revision)
    if len(revisions) != 1:
        raise ValueError("revision manifest reports must use one identical Git revision")
    return next(iter(revisions)), verified


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--single", action="store_true",
                        help="Check one platform before upload. This does not verify cross-platform evidence.")
    parser.add_argument("--wsl", type=Path)
    parser.add_argument("--linux", type=Path)
    parser.add_argument("--windows", type=Path)
    parser.add_argument("--revision-manifest", type=Path,
                        help="JSON {reports:{platform:{path,revision,sha256}}}; bind reports to one revision and exact bytes")
    args = parser.parse_args()
    reports = {key: path for key, path in (("wsl", args.wsl), ("linux", args.linux),
                                           ("windows", args.windows)) if path is not None}
    if args.single:
        if len(reports) != 1:
            parser.error("--single requires exactly one platform report")
    elif not args.wsl or not args.linux:
        parser.error("cross-platform validation requires --wsl and --linux")
    if args.revision_manifest:
        try:
            revision, verified = validate_revision_manifest(args.revision_manifest, reports)
        except ValueError as error:
            parser.error(str(error))
    else:
        revision, verified = None, {}
    seen = set()
    for platform, path in reports.items():
        try:
            # Parse the same bytes whose digest was checked, even if a file is replaced.
            raw = verified[platform] if revision else path.read_bytes()
            generations = validate(json.loads(raw.decode("utf8")), platform)
        except (OSError, ValueError) as error:
            parser.error(str(error))
        if seen & generations:
            parser.error(f"{platform}: generation shared across reports")
        seen.update(generations)
    label = "Validated single T11 report for " if args.single else "Validated T11 reports for "
    suffix = f" at revision {revision}" if revision else ""
    print(label + ", ".join(reports) + suffix)


if __name__ == "__main__":
    main()
