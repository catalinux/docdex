#requires -Version 7.3
$ErrorActionPreference='Stop'
. "$PSScriptRoot/guards.ps1"

function Assert-Rejected([scriptblock]$action,$message) {
    try { & $action } catch {
        if ($_.Exception.Message -like "*$message*") { return }
        throw
    }
    throw "Expected rejection: $message"
}

# All network/process operations below are doubles. No live launcher is loaded.
function Get-Binding { return @{'x-docdex-repo-id'='A'} }
function Invoke-RestMethod($Uri,$Headers,$TimeoutSec) {
    if ($Uri -like '*/diagnostics/resources') {
        $fixture.reads++
        if ($fixture.change -and $fixture.reads -gt 1) { return @{repositories=@($fixture.repositories[0])} }
        return $fixture
    }
    if ($Uri -ne 'mock/v1/index/status') { throw 'Unexpected endpoint' }
    $id=$Headers['x-docdex-repo-id']
    if ($id -eq 'B') { return $second }
    return @{repo_id='A'; indexing_in_progress=$false}
}
function Get-CimInstance($ClassName,$Filter) {
    if ($Filter -ne "ParentProcessId=17 AND Name='docdexd.exe'") { throw 'Unscoped process search' }
    return $children
}
function Get-Process($Id) {
    if ($Id -eq 99) { return $unrelated }
    if ($Id -ne 18) { throw 'Unexpected process' }
    return $candidate
}
function New-FakeProcess($id,$path) {
    $proc=[pscustomobject]@{Id=$id;Path=$path;StartTime=Get-Date;HasExited=$false;Handle=42}
    $proc | Add-Member ScriptMethod Kill { $this.HasExited=$true }
    $proc | Add-Member ScriptMethod WaitForExit { param($timeout) return $this.HasExited }
    return $proc
}
function Start-VerifiedDaemon($exe,$expected,$attempt) {
    $starts.Add($exe)
    if ($exe -eq 'candidate.exe') {
        $attempt.shell=$shell
        $attempt.child=Get-LaunchedDaemon $shell $exe
        $shell.HasExited=$true
        throw 'Simulated MCP failure'
    }
}

$base='mock'
$fixture=@{reads=0;repositories=@(@{repo_id='A';indexing=$false},@{repo_id='B';busy=$true})}
$second=@{repo_id='B';indexing_in_progress=$false}
Assert-Rejected { Assert-IndexIdle } 'busy'
$fixture.repositories[1]=@{repo_id='B';indexing=$false}
$second.reindex_job=@{status='queued'}
Assert-Rejected { Assert-IndexIdle } 'Index active'
$second.reindex_job=$null
$second.indexing_in_progress=$true
Assert-Rejected { Assert-IndexIdle } 'Index active'
$second.indexing_in_progress=$null
Assert-Rejected { Assert-IndexIdle } 'unavailable'
$second.indexing_in_progress=$false
$fixture.change=$true
$fixture.reads=0
Assert-Rejected { Assert-IndexIdle } 'inventory changed'
$fixture.change=$false
Assert-IndexIdle

$tempRoot=(Resolve-Path ([IO.Path]::GetTempPath())).Path.TrimEnd('\')
$repo=Join-Path $tempRoot "release-test-$([guid]::NewGuid())"
$null=New-Item -ItemType Directory -Path $repo
try {
    $homeDir=$repo
    $lock=Enter-ReleaseLock
    try { Assert-Rejected { Enter-ReleaseLock } 'release lock' } finally { $lock.Dispose() }
    (Enter-ReleaseLock).Dispose()

    $sourcePath=Invoke-WithReleaseSource { param($dir) Set-Content "$dir/probe.txt" 'ok'; return $dir }
    if (Test-Path -LiteralPath $sourcePath) { throw 'Success leaked clone' }
    $sentinel=New-Item -ItemType Directory -Path "$repo/target/deploy-other"
    Assert-Rejected { Invoke-WithReleaseSource { throw 'Build failed' } } 'Build failed'
    if (!(Test-Path $sentinel.FullName) -or @(Get-ChildItem "$repo/target").Count -ne 1) { throw 'Incorrect cleanup' }

    $binary="$repo/input.exe"
    Set-Content $binary 'fixture'
    $hash=(Get-FileHash $binary).Hash
    $installed=Install-ReleaseBinary $binary "$repo/bin" $hash
    if ((Install-ReleaseBinary $binary "$repo/bin" $hash) -ne $installed) { throw 'Reuse failed' }
    $saved="$repo/backup.cmd"
    $runner="$repo/launcher.cmd"
    Set-Content $saved 'previous'
    Set-Content $runner 'new'
    $record=@{launcher=(Get-FileHash $saved).Hash;binary=$hash}
    Assert-BackupIntegrity $saved $installed $record
    Set-Content $installed 'different'
    Assert-Rejected { Install-ReleaseBinary $binary "$repo/bin" $hash } 'mismatch'
    Assert-Rejected { Assert-BackupIntegrity $saved $installed $record } 'Backup changed'
    if ((Get-Content $installed) -ne 'different') { throw 'Unexpected overwrite' }

    $shell=New-FakeProcess 17 'cmd.exe'
    $candidate=New-FakeProcess 18 'candidate.exe'
    $unrelated=New-FakeProcess 99 'candidate.exe'
    $children=@()
    Assert-Rejected { Stop-ReleaseAttempt @{shell=$shell} 'candidate.exe' } 'Launcher still active'
    $entry=@{ProcessId=18;ExecutablePath=$candidate.Path;CreationDate=$candidate.StartTime
        CommandLine='"candidate.exe"  "daemon" "--host" "127.0.0.1" "--port" "28491"'}
    $children=@($entry,$entry)
    Assert-Rejected { Get-LaunchedDaemon $shell $candidate.Path } 'Ambiguous'
    $children=@($entry)
    $entry.CreationDate=$candidate.StartTime.AddSeconds(-1)
    Assert-Rejected { Get-LaunchedDaemon $shell $candidate.Path } 'child changed'
    $entry.CreationDate=$candidate.StartTime
    $entry.CommandLine=$entry.CommandLine.Replace('28491','12345')
    Assert-Rejected { Get-LaunchedDaemon $shell $candidate.Path } 'Ambiguous'
    $entry.CommandLine=$entry.CommandLine.Replace('12345','28491')
    $owner=New-FakeProcess 11 'previous.exe'
    $starts=[Collections.Generic.List[string]]::new()
    Assert-Rejected { Invoke-DaemonSwitch $owner 'previous.exe' @{} 'candidate.exe' @{} $saved } 'Simulated MCP failure'
    if (!$candidate.HasExited -or $unrelated.HasExited -or (Get-Content $runner) -ne 'previous' -or
        ($starts -join ',') -ne 'candidate.exe,previous.exe') { throw 'Recovery failed' }
    Write-Host 'PASS: mount inventory, busy/queued/unknown, lock, cleanup, reuse, integrity, ownership and recovery'
} finally {
    $resolved=(Resolve-Path -LiteralPath $repo).Path
    if ($resolved -eq $repo -and (Split-Path $resolved) -eq $tempRoot -and
        !((Get-Item -LiteralPath $repo).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
