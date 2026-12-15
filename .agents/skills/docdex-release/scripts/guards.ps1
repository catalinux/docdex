function Assert-BackupIntegrity($backupPath,$exe,$record) {
    if ((Get-FileHash -LiteralPath $backupPath).Hash -ne $record.launcher -or
        (Get-FileHash -LiteralPath $exe).Hash -ne $record.binary) { throw 'Backup changed' }
}

function Invoke-DaemonSwitch($owner,$old,$before,$next,$expected,$saved) {
    $attempt=@{}
    try {
        $owner.Kill()
        if (!$owner.WaitForExit(15000)) { throw 'Old daemon still running' }
        Start-VerifiedDaemon $next $expected $attempt
    } catch {
        $failure=$_
        Copy-Item -LiteralPath $saved -Destination $runner -Force
        Stop-ReleaseAttempt $attempt $next
        if ($owner.HasExited) { Start-VerifiedDaemon $old $before @{} }
        throw $failure
    }
}

function Enter-ReleaseLock {
    # File sharing is enforced across processes and Windows login sessions.
    # Keep the empty file. The OS releases the handle even after a crash.
    try {
        return [IO.File]::Open("$homeDir\release.lock", 'OpenOrCreate', 'ReadWrite', 'None')
    } catch [IO.IOException] {
        throw "Cannot acquire release lock (another deployment may be active): $_"
    }
}

function Get-IdleMounts($binding) {
    $report=Invoke-RestMethod "$base/v1/diagnostics/resources" -Headers $binding -TimeoutSec 30
    $ids=@{}
    foreach ($entry in $report.repositories) {
        $id=$entry.repo_id
        if ([string]::IsNullOrWhiteSpace($id) -or $ids.ContainsKey($id) -or $entry.busy -or
            $entry.indexing -isnot [bool] -or $entry.indexing) {
            throw 'Mounted repository busy, indexing or unknown'
        }
        $ids[$id]=$true
    }
    if (!$ids.ContainsKey($binding['x-docdex-repo-id'])) { throw 'Incomplete mount inventory' }
    return $ids
}

function Assert-IndexIdle {
    $binding=Get-Binding
    $mounts=Get-IdleMounts $binding
    # Diagnostics alone omit queued jobs and can mask indexer errors.
    foreach ($id in $mounts.Keys) {
        $status=Invoke-RestMethod "$base/v1/index/status" -Headers @{'x-docdex-repo-id'=$id} -TimeoutSec 30
        if ($status.repo_id -ne $id -or $status.indexing_in_progress -isnot [bool] -or
            $status.indexing_in_progress -or $status.reindex_job.status -in 'queued','running') {
            throw 'Index active or unavailable'
        }
    }
    $after=Get-IdleMounts $binding
    if ($after.Count -ne $mounts.Count -or (Compare-Object @($mounts.Keys) @($after.Keys))) {
        throw 'Mount inventory changed'
    }
    Write-Host "Idle repositories: $($mounts.Count)"
}

function Get-LaunchedDaemon($shell, $exe) {
    if (!$shell -or $shell.HasExited) { return }
    $children=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($shell.Id) AND Name='docdexd.exe'")
    if (!$children.Count) { return }
    if ($children.Count -ne 1 -or $children[0].ExecutablePath -ne $exe -or
        $children[0].CommandLine -notmatch '^"[^"]+"\s+"daemon"\s+"--host"\s+"127\.0\.0\.1"\s+"--port"\s+"28491"(\s|$)') {
        throw 'Ambiguous launcher child'
    }
    $child=Get-Process -Id $children[0].ProcessId
    # Pin a process handle before using its identity for verification or cleanup.
    $null=$child.Handle
    if ($child.Path -ne $exe -or $child.StartTime -lt $shell.StartTime -or
        [Math]::Abs(($child.StartTime - $children[0].CreationDate).TotalMilliseconds) -ge 1 -or
        $shell.HasExited -or $child.HasExited) { throw 'Launcher child changed' }
    return $child
}

function Stop-ReleaseAttempt($attempt, $exe) {
    if (!$attempt.shell) { return }
    $child=$attempt.child
    if (!$child) { $child=Get-LaunchedDaemon $attempt.shell $exe }
    if ($child -and !$child.HasExited) {
        if ($child.Path -ne $exe) { throw 'Candidate identity changed' }
        $child.Kill()
        if (!$child.WaitForExit(15000)) { throw 'Candidate still running' }
    }
    if (!$attempt.shell.WaitForExit(5000)) { throw 'Launcher still active. Check ownership before restart.' }
}

function Install-ReleaseBinary($binary,$folder,$hash) {
    if (!(Test-Path -LiteralPath $folder)) { $null=New-Item -ItemType Directory -Path $folder }
    if ((Get-Item -LiteralPath $folder).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked release folder' }
    $next=Join-Path $folder 'docdexd.exe'
    if (!(Test-Path -LiteralPath $next)) { [IO.File]::Copy($binary,$next,$false) }
    if (((Get-Item -LiteralPath $next).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $next).Hash -ne $hash) { throw 'Release binary mismatch' }
    return $next
}

function Invoke-WithReleaseSource([scriptblock]$action) {
    $target=Join-Path $repo 'target'
    if (!(Test-Path -LiteralPath $target)) { $null=New-Item -ItemType Directory -Path $target }
    if ((Get-Item -LiteralPath $target).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked target directory' }
    $source=Join-Path $target "deploy-$([guid]::NewGuid())"
    $null=New-Item -ItemType Directory -Path $source
    try {
        & $action $source
    } finally {
        $resolved=(Resolve-Path -LiteralPath $source).Path
        if ($resolved -ne $source -or (Split-Path $resolved) -ne $target -or
            ((Get-Item -LiteralPath $target).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            ((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing cleanup outside the generated clone'
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
