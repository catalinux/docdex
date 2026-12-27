"""Black-box T17 migration check for an explicitly selected docdexd binary.

The fixture is synthetic and disposable. The executable performs the migration
through its public CLI, with no daemon, service or active state involved.
"""

import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile
from urllib.parse import quote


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


def invoke(binary, job, source=None, rollback=False):
    command = [str(binary), "migrate-state"]
    if source is not None:
        command.extend(("--source", str(source)))
    command.extend(("--job", str(job)))
    if rollback:
        command.append("--rollback")
    env = {"HOME": str(job), "USERPROFILE": str(job)}
    result = subprocess.run(command, capture_output=True, text=True, env={**env})
    if result.returncode == 0:
        try:
            report = json.loads(result.stdout)
        except json.JSONDecodeError as error:
            raise AssertionError(f"CLI returned invalid JSON: {error}: {result.stdout}") from error
        return result, report
    return result, None


def state_root(report):
    home = report["daemon_env"]["HOME"]
    if home.startswith("\\\\?\\"):
        home = home[4:]
    return Path(home) / ".docdex" / "state"


def assert_layout(root, registry):
    copied = json.loads((root / "repos" / "repo_registry.json").read_text(encoding="utf8"))
    assert copied == registry, "repo registry was not isolated byte-for-byte"
    for key in KEYS:
        meta = json.loads((root / "repos" / key / "repo_meta.json").read_text(encoding="utf8"))
        assert meta["fingerprint_sha256"] == key
        assert meta["canonical_path"] == f"C:/synthetic/{key}/repo"


def assert_active(root):
    values = {}
    for key in KEYS:
        database = root / "repos" / key / "memory.db"
        read_only_uri = "file:///" + quote(database.as_posix().lstrip("/"), safe="/: ") + "?mode=ro"
        connection = sqlite3.connect(read_only_uri, uri=True)
        try:
            values[key] = connection.execute("SELECT content FROM memories").fetchone()[0]
            version = connection.execute(
                "SELECT value FROM memory_meta WHERE key='schema_version'"
            ).fetchone()[0]
        finally:
            connection.close()
        assert version == "2", f"{key} did not receive the new schema"
        assert not database.with_name(database.name + "-wal").exists(), f"{key} created a WAL on read"
    assert values == {key: f"{key} old data" for key in KEYS}


def check(binary):
    with tempfile.TemporaryDirectory(prefix="docdex-t17-") as temporary:
        root = Path(temporary)
        source, original, registry = create_fixture(root)

        clean_job = root / "clean-job"
        clean_job.mkdir()
        upgraded, active = invoke(binary, clean_job, source=source)
        assert upgraded.returncode == 0, upgraded.stderr
        assert active["phase"] == "Active"
        active_root = state_root(active)
        assert_layout(active_root, registry)
        assert_active(active_root)
        rolled_back, restored = invoke(binary, clean_job, rollback=True)
        assert rolled_back.returncode == 0, rolled_back.stderr
        assert restored["phase"] == "Restored"
        restored_root = state_root(restored)
        assert_layout(restored_root, registry)
        for key in KEYS:
            assert (restored_root / "repos" / key / "memory.db").read_bytes() == original[key]
            assert (source / "state" / "repos" / key / "memory.db").read_bytes() == original[key]

        dirty_job = root / "dirty-job"
        dirty_job.mkdir()
        _, dirty_active = invoke(binary, dirty_job, source=source)
        dirty_root = state_root(dirty_active)
        dirty_database = dirty_root / "repos" / "alpha" / "memory.db"
        connection = sqlite3.connect(dirty_database)
        try:
            connection.execute("UPDATE memories SET content='post-upgrade dirty write'")
            connection.commit()
        finally:
            connection.close()
        refused, _ = invoke(binary, dirty_job, rollback=True)
        assert refused.returncode != 0, "rollback unexpectedly hid a post-upgrade write"
        assert "generation changed" in refused.stderr.lower(), refused.stderr
        assert (source / "state" / "repos" / "alpha" / "memory.db").read_bytes() == original["alpha"]
        return {
            "clean_upgrade": "Active",
            "clean_rollback": "Restored",
            "dirty_rollback": "refused",
            "repositories": list(KEYS),
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True,
                        help="explicit packaged docdexd executable to test")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    result = check(binary)
    print(json.dumps({"binary": str(binary), "binary_sha256": digest, **result}, sort_keys=True))


if __name__ == "__main__":
    main()
