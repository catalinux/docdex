"""Check watcher-free reconciliation reports emitted by src/index/content.rs."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
from uuid import UUID


TERMS = ("alpha", "bravo", "gamma")
PHASES = ("initial", "reconciled", "verified_batch", "deleted", "reopened")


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wsl", type=Path, required=True)
    parser.add_argument("--linux", type=Path, required=True)
    parser.add_argument("--windows", type=Path)
    reports = vars(parser.parse_args())
    seen = set()
    for platform, path in reports.items():
        if path is None:
            continue
        try:
            generations = validate(json.loads(path.read_text(encoding="utf8")), platform)
        except (OSError, ValueError) as error:
            parser.error(str(error))
        if seen & generations:
            parser.error(f"{platform}: generation shared across reports")
        seen.update(generations)
    print("Validated T11 reports for " + ", ".join(key for key, path in reports.items() if path))


if __name__ == "__main__":
    main()
