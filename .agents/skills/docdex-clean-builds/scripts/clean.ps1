#requires -Version 7.0
[CmdletBinding()]
param([switch]$Apply)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'This cleanup is for Windows builds.' }

# Derive the checkout from this installed skill, never from the working directory.
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..\..'))
$gitRoot = git -C $root rev-parse --show-toplevel
if ($LASTEXITCODE -ne 0 -or [IO.Path]::GetFullPath($gitRoot) -ne $root -or
    !(Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^name\s*=\s*"docdexd"\s*$' -Quiet)) {
    throw 'Expected the Docdex checkout.'
}

$debug = Join-Path $root 'target\debug'
foreach ($path in @($root, (Join-Path $root 'target'), $debug)) {
    if (!(Test-Path -LiteralPath $path)) {
        Write-Output 'No target\debug directory to clean.'
        return
    }
    $item = Get-Item -LiteralPath $path -Force
    if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Resolve-Path -LiteralPath $path).ProviderPath -ne $path) {
        throw "Unexpected directory or link: $path"
    }
}

$tracked = git -C $root ls-files -- target/debug
if ($LASTEXITCODE -ne 0 -or $tracked) { throw 'Cannot confirm an untracked debug directory.' }
git -C $root check-ignore -q -- target/debug
if ($LASTEXITCODE -ne 0) { throw 'target/debug must be ignored by Git.' }

$folders = '.fingerprint', 'build', 'deps', 'examples', 'incremental'
$files = '.cargo-lock', '.cargo-build-lock', '.cargo-artifact-lock', 'docdexd.exe', 'docdexd.pdb', 'docdexd.d'
if (!(Test-Path -LiteralPath (Join-Path $debug '.cargo-lock') -PathType Leaf)) {
    throw 'Missing Cargo marker.'
}
foreach ($entry in Get-ChildItem -LiteralPath $debug -Force) {
    $allowed = if ($entry.PSIsContainer) { $folders } else { $files }
    if ($entry.Name -notin $allowed) { throw "Review unexpected entry: $($entry.FullName)" }
}

# PowerShell 7 does not follow directory links during recursion by default.
$bytes = 0L
Get-ChildItem -LiteralPath $debug -Recurse -Force | ForEach-Object {
    if ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked entry: $($_.FullName)" }
    if (!$_.PSIsContainer) { $bytes += $_.Length }
}
$drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($root))
$before = $drive.AvailableFreeSpace
Write-Output ("{0} | {1:N2} GiB logical | {2:N2} GiB free" -f $debug, ($bytes / 1GB), ($before / 1GB))
if (!$Apply) { return }

$launcher = Join-Path $env:LOCALAPPDATA 'docdex\run-daemon.cmd'
if ((Test-Path -LiteralPath $launcher) -and
    (Select-String -LiteralPath $launcher -Pattern 'target[\\/]debug(?:[\\/]|["\s]|$)' -Quiet)) {
    throw 'The Docdex launcher references a debug build.'
}
$busy = Get-Process | Where-Object {
    $_.ProcessName -in 'cargo', 'rustc' -or
    ($_.Path -and $_.Path.StartsWith("$debug\", [StringComparison]::OrdinalIgnoreCase)) -or
    ($_.ProcessName -like 'docdexd*' -and !$_.Path)
}
if ($busy) { throw "Check running processes before cleaning: $($busy.Id -join ', ')" }
Remove-Item -LiteralPath $debug -Recurse -Force
if (Test-Path -LiteralPath $debug) { throw "Cleanup incomplete: $debug" }
$after = $drive.AvailableFreeSpace
Write-Output ("Free space changed by {0:N2} GiB | {1:N2} GiB free" -f (($after - $before) / 1GB), ($after / 1GB))
