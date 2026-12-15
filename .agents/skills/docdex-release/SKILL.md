---
name: docdex-release
description: Build, verify, activate or roll back the local Docdex Windows daemon from catalinux. Use for “pune la lucru”, “instalează ultimul release Docdex” or checking release readiness on this PC.
---

Run PowerShell 7.3+ from the Docdex root on the Windows host. The helper handles routine checks without model calls. Never publish, merge, stage or stash as part of this workflow.

## Delegation

For an actual release, rollback or readiness request, the root agent should delegate the procedure below to one worker using `gpt-6-luna`, medium reasoning and `fork_turns="none"` when available and permitted. Skip delegation if already running on Luna, the user opts out, or the request is about editing or reviewing this skill. Workers execute directly and never delegate again.

Give the worker the absolute repository and skill paths, the user's exact request, selected commit or backup, conditions and current authorization boundaries. Assign it sole responsibility for this run. Preserve other work in the shared checkout. A check or test never authorizes switching. Return a concise result with evidence, any blocker and the last completed step.

The root waits without running a second deployment, verifies the result and reports it. If the worker stops, reconcile the live build, launcher and any ongoing process before resuming. Never retry a switch blindly. If Luna or delegation is unavailable, state that and run the authorized procedure directly unless the user required Luna exclusively.

## Procedure

1. Run `& .\.agents\skills\docdex-release\scripts\release.ps1` for preflight. Compare remote heads with local refs. If stale, fetch before assessing ancestry. For unmerged branches use `git cherry catalinux <branch>` to detect equivalent patches. Report local-only commits and work in progress. For conditional requests stop if the condition is unmet. Honor an explicitly selected local commit even with a dirty checkout.
2. With deployment authorization, pin the selected SHA from preflight and run `& .\.agents\skills\docdex-release\scripts\release.ps1 -Mode Deploy -Commit <sha>`. Wait for Cargo and the isolated smoke test. Use `-Mode Test` with the same SHA to test an existing target/release/docdexd.exe without switching. Use `-Mode Activate` only for an already built release from a known clean clone. Both recheck embedded identity. Keep work in progress outside the build. Do not restart during another deployment or an active indexing job.
3. Check live MCP stats and a scoped search after the switch. If the index needs rebuilding, use the authorized repo only and verify completion. Report commit, build ID, health, test scope, excluded changes and exact rollback command. Keep the prior binary and launcher.

Deploy, Activate and Rollback share an exclusive file handle. Leave release.lock in place. If locked, wait for the other operation to finish and repeat preflight. The script checks all mounted repositories for active and queued indexing immediately before switching. Busy, missing or changing inventory blocks the switch. Avoid scheduling new jobs during the switch because the daemon does not reserve an idle window.

Each run cleans up only its own generated clone. Retry an interrupted Activate with the same verified binary. Existing versioned files must match SHA-256. Stop on mismatch and preserve both copies.

For an authorized rollback run `& .\.agents\skills\docdex-release\scripts\release.ps1 -Mode Rollback -Backup <absolute-backup-path>`. Keep the adjacent .cmd.json manifest. If the service is already down, inspect the listener and launcher first. Check launcher and binary hashes against the manifest before restoring the known backup to run-daemon.cmd. Launch it hidden only with no conflicting process and check health, build identity and MCP. Stop on ambiguous ownership. Never kill processes by name or executable path alone.

After changing the helper, run `& .\.agents\skills\docdex-release\scripts\test-release.ps1` for isolated regression tests. Use Check and Test for host verification without switching the live daemon.
