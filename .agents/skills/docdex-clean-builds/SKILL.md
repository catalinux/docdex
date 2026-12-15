---
name: docdex-clean-builds
description: Preview or clean generated Cargo debug artifacts in this Docdex checkout on Windows. Use for requests to free disk space from Docdex builds, including „curăță compilările Docdex” or „eliberează spațiu din target”.
---

Run from the checkout root with PowerShell 7. Preview first.

```powershell
& .\.agents\skills\docdex-clean-builds\scripts\clean.ps1
```

For a size inquiry, label the preview as debug size only. If asked for the whole build footprint, measure the other target entries separately without following links. Stop before deletion. For a cleanup request, confirm the printed path belongs to the intended checkout. Check the host process list if sandbox visibility is limited. Check that the active Docdex launcher does not depend on this debug binary (on Windows inspect `%LOCALAPPDATA%\docdex\run-daemon.cmd` if present). Wait for builds or tests using it to finish. Do not stop services.

With current authorization to delete generated builds, run the same command with `-Apply`. If a guard fails, report the specific blocker and preserve unknown files. Never escalate the scope to the whole `target` directory. It can contain scripts, logs, verification data and release binaries.

Report the measured free-space change, remaining free space and anything skipped. Cargo may hard-link files, so logical size can exceed reclaimed space. The next debug build will regenerate the removed artifacts.
