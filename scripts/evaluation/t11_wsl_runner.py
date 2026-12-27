r"""Reproduce the missing T11 WSL report against a pinned source revision.

The CLI must run inside a real WSL distribution. It copies the pinned
Linux and Windows reports into a new output directory, exports the requested
revision into an isolated source directory, runs the reconciliation test there,
and validates all three reports through ``validate_t11.py``. Existing evidence
is never modified. The Windows CI job calls replay_hosted to run the same
Linux test executable under WSL 2 without a second Rust build.

Example (Python 3.12+, whose ``tarfile`` supports ``filter='data'``)::

    python3 -B scripts/evaluation/t11_wsl_runner.py --repo . \
      --revision bc7352ec596b6a8cdd2fd4be4cb069739a11260e \
      --evidence docs/roadmap/evidence/t11-bc7352e \
      --output "$HOME/t11-wsl-bc7352e"
"""

from __future__ import annotations

import argparse
from hashlib import file_digest, sha256
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
from typing import Callable

from validate_t11 import validate, validate_revision_manifest


FULL_REVISION = re.compile(r"[0-9a-f]{40}")
PLATFORMS = ("linux", "windows")


def is_wsl(proc_root: Path = Path("/proc")) -> bool:
    """Return true only for a Linux kernel identifying itself as WSL."""
    try:
        release = (proc_root / "sys/kernel/osrelease").read_text(encoding="utf8")
    except (OSError, UnicodeError):
        return False
    return "microsoft" in release.lower()


def resolve_revision(repo: Path, revision: str) -> str:
    if not FULL_REVISION.fullmatch(revision):
        raise ValueError("revision must be one full 40-character Git commit SHA")
    completed = subprocess.run(
        ["git", "rev-parse", "--verify", "--end-of-options", f"{revision}^{{commit}}"],
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
    )
    resolved = completed.stdout.strip()
    if resolved != revision:
        raise ValueError("revision is not the exact commit supplied")
    return resolved


def repository_root(repo: Path) -> Path:
    """Resolve a checkout root so archive paths never depend on cwd."""
    completed = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"],
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
    )
    return Path(completed.stdout.strip()).resolve()


def copy_tree_from_archive(repo: Path, revision: str, destination: Path) -> None:
    archive = subprocess.run(
        ["git", "archive", "--format=tar", revision],
        cwd=repo,
        check=True,
        capture_output=True,
    ).stdout
    destination.mkdir(parents=False)
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:") as tar:
        root = destination.resolve()
        for member in tar.getmembers():
            target = (root / member.name).resolve()
            if target != root and root not in target.parents:
                raise ValueError(f"archive member escapes source directory: {member.name}")
            if member.issym() or member.islnk():
                raise ValueError(f"archive contains unsupported link: {member.name}")
            tar.extract(member, root, filter="data")


def run_reconciliation(source: Path, report: Path, target: Path, log: Path) -> None:
    target.mkdir(parents=False)
    env = dict(os.environ)
    env["DOCDEX_T11_REPORT"] = str(report)
    env["CARGO_TARGET_DIR"] = str(target)
    command = [
        "cargo",
        "test",
        "--locked",
        "--lib",
        "same_timestamp_and_size_are_verified_without_watcher",
    ]
    with log.open("w", encoding="utf8") as stream:
        completed = subprocess.run(command, cwd=source, env=env, stdout=stream, stderr=subprocess.STDOUT)
    if completed.returncode:
        raise RuntimeError(f"WSL reconciliation failed with exit {completed.returncode}")
    if not report.is_file() or report.stat().st_size == 0:
        raise RuntimeError("reconciliation completed without a non-empty WSL report")


def write_manifest(output: Path, revision: str, verified: dict[str, bytes]) -> Path:
    reports = {}
    for platform in ("wsl", "linux", "windows"):
        path = output / f"{platform}.json"
        reports[platform] = {
            "path": path.name,
            "revision": revision,
            "sha256": sha256(verified[platform]).hexdigest(),
        }
    manifest = output / "manifest.pending.json"
    manifest.write_text(json.dumps({"revision": revision, "reports": reports}, indent=2) + "\n", encoding="utf8")
    return manifest


def validate_output(repo: Path, output: Path, manifest: Path) -> None:
    validator = Path(__file__).with_name("validate_t11.py")
    reports = [
        "--wsl", str(output / "wsl.json"),
        "--linux", str(output / "linux.json"),
        "--windows", str(output / "windows.json"),
        "--revision-manifest", str(manifest),
    ]
    result = subprocess.run(
        [sys.executable, "-B", str(validator), *reports], cwd=repo, capture_output=True, text=True
    )
    if result.returncode:
        raise ValueError(f"T11 report validation failed: {result.stderr.strip()}")


def validate_native_reports(verified: dict[str, bytes]) -> None:
    """Validate the native reports before starting the WSL build."""
    seen = set()
    for platform in PLATFORMS:
        try:
            report = json.loads(verified[platform].decode("utf8"))
            generations = validate(report, platform)
        except (UnicodeDecodeError, json.JSONDecodeError, ValueError) as error:
            raise ValueError(f"invalid pinned {platform} report: {error}") from error
        if seen & generations:
            raise ValueError(f"{platform}: generation shared across native reports")
        seen.update(generations)


def publish_reports(repo, output, revision, verified, validator):
    pending = write_manifest(output, revision, verified)
    validator(repo, output, pending)
    pending.rename(output / "manifest.json")
    return output


def run_hosted_probe(probe: Path, digest: str) -> bytes:
    # Keep both the repository and the index on the WSL filesystem.
    # Only the verified executable and the resulting report cross the mount.
    report = probe.parent / "wsl.json"
    if report.exists():
        raise FileExistsError(f"refusing to reuse WSL report: {report}")
    subprocess.run(
        ["wsl.exe", "-d", "Ubuntu-24.04", "-u", "root", "--cd", str(probe.parent),
         "--exec", "bash", "-seu", "--", digest],
        input=b"""
        uname -r
        grep -qi 'microsoft.*WSL2' /proc/sys/kernel/osrelease
        work=$(mktemp -d /tmp/t11.XXXXXXXX)
        install -m 755 t11-probe "$work/probe"
        echo "$1  $work/probe" | sha256sum --check
        export TMPDIR="$work" DOCDEX_T11_REPORT="$work/wsl.json"
        "$work/probe" same_timestamp_and_size_are_verified_without_watcher
        cp "$work/wsl.json" wsl.json
        """,
        check=True,
    )
    return report.read_bytes()


def replay_hosted(artifacts: Path, output: Path, revision: str, digest: str) -> Path:
    """Consume only artifacts downloaded from this run at the checked-out SHA."""
    repo = Path.cwd()
    if not FULL_REVISION.fullmatch(revision) or subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=repo, text=True
    ).strip() != revision:
        raise ValueError("T11 revision differs from checkout")
    verified = {
        os_name.lower(): (artifacts / f"t11-{os_name}-{revision}" / "t11-reconciliation.json").read_bytes()
        for os_name in ("Linux", "Windows")
    }
    validate_native_reports(verified)
    probe = artifacts / f"t11-probe-{revision}" / "t11-probe"
    with probe.open("rb") as stream:
        if file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError("the WSL probe differs from the native test executable")
    output.mkdir()
    verified["wsl"] = run_hosted_probe(probe, digest)
    for platform, raw in verified.items():
        (output / f"{platform}.json").write_bytes(raw)
    publish_reports(repo, output, revision, verified, validate_output)
    print(f"Validated WSL 2, Linux and Windows reports at {revision}")
    return output


def reproduce(
    repo: Path,
    revision: str,
    evidence: Path,
    output: Path,
    *,
    wsl_check: Callable[[], bool] = is_wsl,
    runner: Callable[[Path, Path, Path, Path], None] = run_reconciliation,
    validator: Callable[[Path, Path, Path], None] = validate_output,
) -> Path:
    if not wsl_check():
        raise RuntimeError("a genuine WSL kernel is required")
    repo = repository_root(repo)
    revision = resolve_revision(repo, revision)
    if output.exists():
        raise FileExistsError(f"refusing to reuse output directory: {output}")
    pinned = {platform: evidence / f"{platform}.json" for platform in PLATFORMS}
    manifest = evidence / "manifest.json"
    manifest_revision, verified = validate_revision_manifest(manifest, pinned)
    if manifest_revision != revision:
        raise ValueError("pinned report revision does not match requested revision")
    validate_native_reports(verified)

    output.mkdir(parents=False)
    for platform in PLATFORMS:
        (output / f"{platform}.json").write_bytes(verified[platform])
    source = output / "source"
    report = output / "wsl.json"
    copy_tree_from_archive(repo, revision, source)
    runner(source, report, output / "target", output / "wsl-test.log")
    for platform in PLATFORMS:
        if (output / f"{platform}.json").read_bytes() != verified[platform]:
            raise RuntimeError(f"native {platform} report changed during WSL reconciliation")
    verified["wsl"] = report.read_bytes()
    return publish_reports(repo, output, revision, verified, validator)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--revision", required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        output = reproduce(args.repo.resolve(), args.revision, args.evidence.resolve(), args.output.resolve())
    except (FileExistsError, OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Created matched T11 WSL evidence in {output}")


if __name__ == "__main__":
    main()
