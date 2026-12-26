[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)]
    [string]$LatestBackup,
    [switch]$Installed
)

$ErrorActionPreference = 'Stop'
$latest = Get-Item -LiteralPath $LatestBackup -Force
$buildRoot = Join-Path (Split-Path -Parent $PSScriptRoot) '.build'
$directory = $latest.Directory
if ($latest.PSIsContainer -or ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    -not (Test-Path -LiteralPath (Join-Path $directory.FullName 'fishcreen.exe') -PathType Leaf)) {
    throw 'Expected a backup next to fishcreen.exe in a regular directory.'
}
if ($Installed) {
    $keep = 2
    if ($directory.FullName -eq $buildRoot) { throw 'Expected an installed copy.' }
} elseif ($directory.FullName -eq $buildRoot) {
    $keep = 3
} else {
    throw 'Backup directory does not match the requested retention policy.'
}

# File copies inherit the old executable's write time. Use the backup name instead.
$backups = @(Get-ChildItem -LiteralPath $directory.FullName -File -Filter 'fishcreen.exe.*.bak' |
    Where-Object {
        $stamp = [datetime]::MinValue
        -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
            $_.Name -match '^fishcreen\.exe\.([0-9]{8}-[0-9]{6})\.bak$' -and
            [datetime]::TryParseExact($Matches[1], 'yyyyMMdd-HHmmss',
                [cultureinfo]::InvariantCulture, [Globalization.DateTimeStyles]::None, [ref]$stamp)
    } | Sort-Object Name -Descending)

if ($latest.FullName -notin ($backups | Select-Object -First $keep).FullName) {
    throw 'Cannot safely retain the current rollback backup. No backups removed.'
}
foreach ($file in ($backups | Select-Object -Skip $keep)) {
    if ($PSCmdlet.ShouldProcess($file.FullName, 'Remove old fishcreen backup')) {
        Remove-Item -LiteralPath $file.FullName
    }
}
