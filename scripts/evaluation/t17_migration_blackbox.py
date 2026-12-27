"""Black-box T17 migration check for an explicitly selected docdexd binary.

The fixture is synthetic and disposable. The executable performs the migration
through its public CLI, with no daemon, service or active state involved.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile


KEYS = ("alpha", "beta")


def create_fixture(root):
    source = root / "source"
    repos = source / "state" / "repos"
    repos.mkdir(parents=True)
    fixture_sql = Path(__file__).resolve().parents[2] / "src" / "state_layout" / "fixtures" / "memory-v1.sql"
    schema = fixture_sql.read_text(encoding="utf8")
    registry = {"version": 1, "repos": {}}
    original = {}
    for key in KEYS:
        directory = repos / key
        directory.mkdir()
        meta = {
            "version": 1,
            "fingerprint_sha256": key,
            "canonical_path": f"C:/synthetic/{key}/repo",
        }
        (directory / "repo_meta.json").write_text(json.dumps(meta), encoding="utf8")
        registry["repos"][key] = {
            "state_key": key,
            "canonical_path": meta["canonical_path"],
        }
        database = directory / "memory.db"
        connection = sqlite3.connect(database)
        try:
            connection.execute("CREATE TABLE facts(body TEXT)")
            connection.execute("INSERT INTO facts(body) VALUES (?)", (f"{key} old data",))
            connection.executescript(schema)
        finally:
            connection.close()
        original[key] = database.read_bytes()
    (repos / "repo_registry.json").write_text(json.dumps(registry), encoding="utf8")
    return source, original, registry


CLI_TIMEOUT_SECONDS = 60


def canonical(path):
    """Resolve an existing path without allowing a symlinked component."""
    candidate = Path(path)
    for component in (candidate, *candidate.parents):
        if component.exists() and component.is_symlink():
            raise AssertionError(f"symlink escape in state path: {path}")
    return candidate.resolve(strict=True)


def report_path(value):
    value = str(value)
    if value.startswith("\\\\?\\"):
        value = value[4:]
    return Path(value)


def state_root(report, job):
    """Validate both reported roots before any fixture SQL is opened."""
    expected_job = canonical(job)
    environment = report.get("daemon_env")
    if not isinstance(environment, dict):
        raise AssertionError("migration report has no daemon_env")
    reported_home = report_path(environment.get("HOME", ""))
    reported_state = report_path(environment.get("DOCDEX_STATE_DIR", ""))
    reported_home = canonical(reported_home)
    try:
        reported_home.relative_to(expected_job)
    except ValueError as error:
        raise AssertionError(
            f"daemon HOME escaped job: {reported_home} is outside {expected_job}"
        ) from error
    expected_state = reported_home / ".docdex" / "state"
    if reported_state != expected_state or canonical(reported_state) != expected_state:
        raise AssertionError(
            f"DOCDEX_STATE_DIR escaped job: {reported_state} != {expected_state}"
        )
    for key in KEYS:
        db = expected_state / "repos" / key / "memory.db"
        if canonical(db) != db or not db.is_file():
            raise AssertionError(f"unexpected database path for {key}")
    return expected_state


def invoke(binary, job, source=None, rollback=False):
    command = [str(binary), "migrate-state"]
    if source is not None:
        command.extend(("--source", str(source)))
    command.extend(("--job", str(job)))
    if rollback:
        command.append("--rollback")
    keep = {"PATH", "SYSTEMROOT", "WINDIR", "PATHEXT", "TEMP", "TMP", "TMPDIR", "LANG", "LD_LIBRARY_PATH"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keep}
    env.update({
        "HOME": str(job),
        "USERPROFILE": str(job),
        "DOCDEX_STATE_DIR": str(job / ".docdex" / "state"),
        "DOCDEX_CONFIG_PATH": str(job / ".docdex" / "config.toml"),
        "DOCDEX_WEB_ENABLED": "0",
    })
    try:
        result = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="strict",
            env=env,
            timeout=CLI_TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        raise AssertionError(
            f"migration CLI exceeded {CLI_TIMEOUT_SECONDS}s: {command}"
        ) from error
    if result.returncode == 0:
        try:
            report = json.loads(result.stdout)
        except json.JSONDecodeError as error:
            raise AssertionError(f"CLI returned invalid JSON: {error}: {result.stdout}") from error
        return result, report
    return result, None


def assert_layout(root, registry):
    copied = json.loads((root / "repos" / "repo_registry.json").read_text(encoding="utf8"))
    assert copied == registry, "repo registry changed"
    for key in KEYS:
        meta = json.loads((root / "repos" / key / "repo_meta.json").read_text(encoding="utf8"))
        assert meta["fingerprint_sha256"] == key
        assert meta["canonical_path"] == f"C:/synthetic/{key}/repo"


def assert_active(root):
    values = {}
    for key in KEYS:
        database = root / "repos" / key / "memory.db"
        read_only_uri = database.as_uri() + "?mode=ro"
        connection = sqlite3.connect(read_only_uri, uri=True)
        try:
            values[key] = connection.execute("SELECT content FROM memories").fetchall()
            version = connection.execute(
                "SELECT value FROM memory_meta WHERE key='schema_version'"
            ).fetchone()[0]
        finally:
            connection.close()
        assert version == "2", f"{key} did not receive the new schema"
        assert not database.with_name(database.name + "-wal").exists(), f"{key} created a WAL on read"
    assert values == {key: [(f"{key} old data",)] for key in KEYS}


def assert_state_escape_rejected(job):
    """Keep path validation covered even when the CLI emits a bad report."""
    outside = job.parent / "outside-job"
    outside.mkdir()
    report = {
        "daemon_env": {
            "HOME": str(job),
            "DOCDEX_STATE_DIR": str(outside / ".docdex" / "state"),
        }
    }
    try:
        state_root(report, job)
    except AssertionError as error:
        assert "DOCDEX_STATE_DIR escaped job" in str(error)
    else:
        raise AssertionError("state root outside job was accepted")


def check(binary):
    with tempfile.TemporaryDirectory(prefix="docdex-t17-") as temporary:
        root = Path(temporary).resolve()
        source, original, registry = create_fixture(root)

        clean_job = root / "clean-job"
        clean_job.mkdir()
        assert_state_escape_rejected(clean_job)
        upgraded, active = invoke(binary, clean_job, source=source)
        assert upgraded.returncode == 0, upgraded.stderr
        assert active["phase"] == "Active"
        active_root = state_root(active, clean_job)
        assert_layout(active_root, registry)
        assert_active(active_root)
        rolled_back, restored = invoke(binary, clean_job, rollback=True)
        assert rolled_back.returncode == 0, rolled_back.stderr
        assert restored["phase"] == "Restored"
        restored_root = state_root(restored, clean_job)
        assert_layout(restored_root, registry)
        for key in KEYS:
            assert (restored_root / "repos" / key / "memory.db").read_bytes() == original[key]
            assert (source / "state" / "repos" / key / "memory.db").read_bytes() == original[key]

        dirty_job = root / "dirty-job"
        dirty_job.mkdir()
        dirty_upgrade, dirty_active = invoke(binary, dirty_job, source=source)
        assert dirty_upgrade.returncode == 0, dirty_upgrade.stderr
        assert dirty_active["phase"] == "Active"
        dirty_root = state_root(dirty_active, dirty_job)
        beta_before_dirty_write = (dirty_root / "repos" / "beta" / "memory.db").read_bytes()
        dirty_database = dirty_root / "repos" / "alpha" / "memory.db"
        connection = sqlite3.connect(dirty_database)
        try:
            connection.execute("UPDATE memories SET content='post-upgrade dirty write'")
            connection.commit()
        finally:
            connection.close()
        dirty_alpha_bytes = dirty_database.read_bytes()
        refused, _ = invoke(binary, dirty_job, rollback=True)
        assert refused.returncode != 0, "rollback unexpectedly hid a post-upgrade write"
        assert "generation changed" in refused.stderr.lower(), refused.stderr
        assert dirty_database.read_bytes() == dirty_alpha_bytes, "dirty data was lost"
        assert (dirty_root / "repos" / "beta" / "memory.db").read_bytes() == beta_before_dirty_write
        assert (source / "state" / "repos" / "alpha" / "memory.db").read_bytes() == original["alpha"]
        assert (source / "state" / "repos" / "beta" / "memory.db").read_bytes() == original["beta"]
        return {
            "clean_upgrade": "Active",
            "clean_rollback": "Restored",
            "dirty_rollback": "refused",
            "repositories": list(KEYS),
        }


def main():
    if not __debug__:
        raise SystemExit("refusing optimized Python (-O); checks use assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True,
                        help="explicit packaged docdexd executable to test")
    parser.add_argument("--sha256", required=True,
                        help="expected SHA-256 of --binary (64 hexadecimal digits)")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    with binary.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if len(args.sha256) != 64 or any(character not in "0123456789abcdefABCDEF" for character in args.sha256):
        parser.error("--sha256 must be exactly 64 hexadecimal digits")
    if digest.lower() != args.sha256.lower():
        parser.error(f"--binary SHA-256 mismatch: expected {args.sha256}, got {digest}")
    result = check(binary)
    print(json.dumps({"binary": str(binary), "binary_sha256": digest, **result}, sort_keys=True))


if __name__ == "__main__":
    main()
