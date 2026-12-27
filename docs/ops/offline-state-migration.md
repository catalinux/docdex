# Offline state migration from 0.2.103

Use `docdexd migrate-state` on a **frozen copy** only. The command creates an independent daemon home. It does not configure or start a service. Normal opens of existing memory v1 and knowledge v8 stores retain those schemas. New stores use memory v2 and knowledge v9.

## Packaged black-box rehearsal

Use Python 3.11 or later with an explicit executable and its expected SHA-256. The script creates synthetic `alpha` and `beta` state keys in a temporary directory, verifies the upgraded contents and isolation, performs a clean rollback, then verifies that a post-upgrade write blocks rollback. It never starts a daemon or touches active state.

```powershell
$expected = ((Get-Content -Raw ./docdexd.exe.sha256) -split '\s+')[0]
python -B scripts/evaluation/t17_migration_blackbox.py --binary ./docdexd.exe --sha256 $expected
```

The script requires the expected SHA-256 and refuses to run on a mismatch. The JSON result repeats the exact executable and verified digest, so record both with the test evidence. A release or npm-packaged binary must be supplied explicitly for its own result.

## Prepare a private bundle

Stop all writers before making the copy. Include each database and its matching `-wal` if present. SQLite recreates `-shm` on the private copy. Keep the whole source unchanged until the job finishes. The tool cannot discover a WAL omitted before inventory or establish a common instant across independently copied databases.

Preserve relative paths, repository keys, file permissions and the registry. The supported bundle contains the following files where applicable.

- `state/repos/repo_registry.json` and `state/repos/<key>/repo_meta.json`
- `state/repos/<key>/{memory,knowledge,conversation,symbols,dag}.db`
- `state/conversation_namespaces/<key>/{conversation,knowledge}.db`
- `state/profiles/main.db`, `state/auth/repo_access.sqlite` and `personal_preferences/personal_preferences.db`

Keep keys, browser data, logs and rebuildable indexes outside the bundle. Use a separate, empty, private job directory. On Windows choose a directory with matching inherited access permissions. Migration refuses files whose owner, group or discretionary ACL would differ. On Unix it compares owner, group and mode. Separate access controls such as POSIX extended ACLs require independent verification.

## Migrate and resume

```text
docdexd migrate-state --source <frozen-bundle> --job <private-job>
```

Repeat the same command after interruption. The journal binds the source, versions and integrity manifests. Each phase publishes a completed generation atomically. An unfinished generation stays unreferenced. Keep the job and backup together.

Before activation, the command restores a sealed backup, verifies SQLite integrity and foreign keys, and compares original rows across the schema conversion. Historical recording times remain unknown. A truncated or ambiguous WAL, unexpected schema or digest mismatch blocks activation.

The JSON output gives the journal path and a `daemon_env` object. Apply these variables only to a separate process running the corresponding binary. Use an isolated daemon lock, a free loopback port and an explicit repository. Rebuild indexes for the chosen repository. Keep the normal service configuration unchanged. Repository identity must still resolve to the original state key.

## Restore

Stop the isolated daemon first.

```text
docdexd migrate-state --job <private-job> --rollback
```

Use the newly returned environment for the restored generation. After the backup phase, rollback also works without the source. It never replaces a database in place. If the activated generation contains new data or unrecognized files, automatic rollback fails closed. Preserve both generations and reconcile the changes before switching manually. No reverse conversion of post-upgrade writes or automatic cleanup is provided.
