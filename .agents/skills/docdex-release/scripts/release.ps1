#requires -Version 7.3
[CmdletBinding()]
param(
    [ValidateSet('Check','Deploy','Test','Activate','Rollback')] [string]$Mode='Check',
    [ValidatePattern('^[0-9a-f]{7,40}$')] [string]$Commit,
    [string]$Backup
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$repo=(Resolve-Path "$PSScriptRoot/../../../..").Path
if ((git rev-parse --show-toplevel) -ne $repo.Replace('\','/')) { throw 'Run from Docdex root' }
$homeDir="$HOME\AppData\Local\docdex"
$runner="$homeDir\run-daemon.cmd"
$base='http://127.0.0.1:28491'
. "$PSScriptRoot/guards.ps1"
function Read-LauncherBinary($file) {
    $lines=Get-Content -LiteralPath $file
    if ($lines[-1] -notmatch '^"([^"]+\\docdexd\.exe)" "daemon" "--host" "127\.0\.0\.1" "--port" "28491" ') { throw 'Unknown launcher' }
    $path=(Resolve-Path -LiteralPath $Matches[1]).Path
    if (!$path.StartsWith("$homeDir\bin\",[StringComparison]::OrdinalIgnoreCase)) { throw 'Unexpected binary directory' }
    return $path
}
function Get-LiveBuild {
    if ((Invoke-RestMethod "$base/healthz" -TimeoutSec 5) -ne 'ok') { throw 'healthz failed' }
    Invoke-RestMethod "$base/v1/build-info" -TimeoutSec 5
}
function Get-ListenerProcess($exe) {
    $owners=@(Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort 28491 -State Listen)
    if ($owners.Count -ne 1) { throw 'Ambiguous listener' }
    $proc=Get-Process -Id $owners[0].OwningProcess
    $null=$proc.Handle
    if ($proc.Path -ne $exe) { throw 'Listener and launcher differ' }
    return $proc
}
function Get-Binding {
    $uri=([uri]$repo).AbsoluteUri
    $init=Invoke-RestMethod "$base/v1/initialize" -Method Post -ContentType application/json -Body (@{rootUri=$uri}|ConvertTo-Json) -TimeoutSec 90
    if (!$init.repo_id -or $init.repo_root.Replace('\\?\','') -ne $repo) { throw 'Repo binding failed' }
    return @{'x-docdex-repo-id'=$init.repo_id}
}
function Start-VerifiedDaemon($exe,$expected,$attempt) {
    $attempt.shell=Start-Process -FilePath $env:ComSpec -ArgumentList ('/d /c ""'+$runner+'""') -WindowStyle Hidden -WorkingDirectory $homeDir -PassThru
    for ($i=0; $i -lt 45; $i++) {
        Start-Sleep 1
        if (!$attempt.child) { $attempt.child=Get-LaunchedDaemon $attempt.shell $exe }
        if ($attempt.shell.HasExited -or $attempt.child.HasExited) { throw 'Daemon exited during startup' }
        if (!$attempt.child) { continue }
        try { $live=Get-LiveBuild; break } catch { if($i -eq 44){throw} }
    }
    if (!$attempt.child -or (Get-ListenerProcess $exe).Id -ne $attempt.child.Id -or $attempt.child.HasExited) {
        throw 'Listener is not the launched daemon'
    }
    if ($live.git_commit -ne $expected.git_commit -or $live.build_id -ne $expected.build_id) { throw 'Wrong build' }
    $uri=([uri]$repo).AbsoluteUri
    $body=@{jsonrpc='2.0';id=1;method='tools/list';params=@{rootUri=$uri}}|ConvertTo-Json
    $catalog=Invoke-RestMethod "$base/v1/mcp" -Method Post -Headers (Get-Binding) -ContentType application/json -Body $body -TimeoutSec 90
    if ('docdex_search' -notin $catalog.result.tools.name) { throw 'MCP check failed' }
    Write-Host "LIVE $($live.git_commit) $($live.build_id) MCP=$($catalog.result.tools.Count)"
}
function Invoke-Release {
    $originalHash=(Get-FileHash $runner).Hash
    $old=Read-LauncherBinary $runner
    $before=Get-LiveBuild
    $owner=Get-ListenerProcess $old
    Write-Host "Current $($before.git_commit) $($before.build_id) PID=$($owner.Id)"
    if ($Mode -eq 'Check') {
        git status -sb
        git rev-parse catalinux
        foreach ($branch in (git for-each-ref --format='%(refname:short)' --no-merged=catalinux refs/heads refs/remotes/origin)) {
            Write-Host "Outside history $branch (+ unique patches, - equivalent)"
            git cherry catalinux $branch
        }
        git ls-remote --heads origin
        Assert-IndexIdle
        return
    }
    if ($Mode -eq 'Rollback') {
        $Backup=(Resolve-Path -LiteralPath $Backup).Path
        if ((Split-Path $Backup) -ne $homeDir -or (Split-Path $Backup -Leaf) -notmatch '^run-daemon\.pre-[\w-]+\.cmd$') { throw 'Invalid backup' }
        $next=Read-LauncherBinary $Backup
        $record=Get-Content -Raw -LiteralPath "$Backup.json" | ConvertFrom-Json
        Assert-BackupIntegrity $Backup $next $record
        $expected=$record.build
    } else {
        if (!$Commit) { throw 'Pin a commit' }
        $sha=git rev-parse --verify "$Commit^{commit}"
        git merge-base --is-ancestor $sha catalinux
        if ($Mode -ne 'Test' -and $before.git_commit -eq $sha) { Write-Host 'Already live'; return }
        $binary="$repo\target\release\docdexd.exe"
        $verified=Invoke-WithReleaseSource {
            param($source)
            git clone --quiet --local --no-hardlinks --no-checkout $repo $source
            git -C $source checkout --quiet --detach $sha
            if ((git -C $source rev-parse HEAD) -ne $sha -or (git -C $source status --porcelain)) { throw 'Checkout mismatch' }
            if ($Mode -eq 'Deploy') {
                Push-Location $source
                try {
                    & "$HOME\.cargo\bin\cargo.exe" build --locked --release --bin docdexd -j 6 --target-dir "$repo\target" | Out-Host
                } finally { Pop-Location }
            }
            $hash=(Get-FileHash $binary).Hash
            $python="$HOME\.cache\codex-runtimes\codex-primary-runtime\dependencies\python\python.exe"
            $smoke=@'
import sys, tempfile, json
from pathlib import Path
sys.path.insert(0, str(Path(sys.argv[1]) / "scripts/evaluation"))
from daemon import serve
with tempfile.TemporaryDirectory() as tmp:
    repo = Path(tmp) / "repo"
    repo.mkdir()
    (repo / "a.js").write_text("import './b.ts';\n", encoding="utf8")
    (repo / "b.ts").write_text("export const ReleaseProbe = 1;\n", encoding="utf8")
    with serve(Path(sys.argv[2]), repo, "on") as client:
        assert client.build["git_commit"] == sys.argv[3], client.build
        result = client.request("/search?q=ReleaseProbe&check_worktree=true", 20)
        assert result["meta"]["query"]["freshness"]["worktree"]["status"] == "metadata_match"
        assert result["hits"][0]["content_verification"]["status"] == "verified"
        assert client.tool("docdex_search", {"query":"ReleaseProbe", "repo_only":True}, 20)["hits"]
        graph = client.tool("docdex_impact_graph", {"file":"a.js"}, 20)
        assert graph["coverage"]["edgeObservation"] == "observed" and "b.ts" in graph["outbound"]
        print(json.dumps(client.build))
'@
            $expected=(& $python -I -B -c $smoke $source $binary $sha) | ConvertFrom-Json
            if ($expected.git_commit -ne $sha -or !([guid]$expected.build_id) -or (Get-FileHash $binary).Hash -ne $hash) { throw 'Unverified binary' }
            Write-Host "Smoke passed $sha $($expected.build_id) SHA256=$hash"
            return @{build=$expected;hash=$hash}
        }
        $expected=$verified.build
        if ($Mode -eq 'Test') { return }
        $folder="$homeDir\bin\catalinux-$($sha.Substring(0,7))-$($expected.build_id)"
        $next=Install-ReleaseBinary $binary $folder $verified.hash
    }
    $saved="$homeDir\run-daemon.pre-$($before.git_commit.Substring(0,7))-$([guid]::NewGuid()).cmd"
    $temp="$saved.new"
    $manifest=@{build=$before;launcher=$originalHash;binary=(Get-FileHash $old).Hash}
    if ($Mode -eq 'Rollback') { Copy-Item -LiteralPath $Backup -Destination $temp }
    else { [IO.File]::WriteAllText($temp,[IO.File]::ReadAllText($runner).Replace($old,$next)) }
    try {
        Assert-IndexIdle
        if ((Read-LauncherBinary $temp) -ne $next -or (Get-FileHash $runner).Hash -ne $originalHash -or (Get-ListenerProcess $old).Id -ne $owner.Id -or $owner.HasExited) { throw 'Launcher or PID changed' }
        $manifest | ConvertTo-Json | Set-Content -LiteralPath "$saved.json"
        [IO.File]::Replace($temp,$runner,$saved)
    } finally {
        if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
    }
    Write-Host "Rollback -Mode Rollback -Backup '$saved'"
    Invoke-DaemonSwitch $owner $old $before $next $expected $saved
}

$lock=$null
try {
    if ($Mode -in 'Deploy','Activate','Rollback') { $lock=Enter-ReleaseLock }
    Invoke-Release
} finally {
    if ($lock) { $lock.Dispose() }
}
