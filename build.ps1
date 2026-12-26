[CmdletBinding()]
param(
    [string]$OutputDirectory = (Join-Path $PSScriptRoot '.build'),
    [switch]$NoDeploy,
    [switch]$Launch,
    [switch]$Preview
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location -LiteralPath $projectRoot
try {
    & cargo build --locked --release --manifest-path desktop/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Rust release build failed.' }
    $metadata = & cargo metadata --manifest-path desktop/Cargo.toml --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate Cargo output.' }
    $artifact = Join-Path ($metadata | ConvertFrom-Json).target_directory 'release\fishcreen.exe'
    if (-not (Test-Path -LiteralPath $artifact)) { throw "Missing artifact: $artifact" }
    $destination = $artifact
    # A preview must never replace the installed program by default.
    if (-not $NoDeploy -and (-not $Preview -or $PSBoundParameters.ContainsKey('OutputDirectory'))) {
        $resolvedOutput = [IO.Path]::GetFullPath($OutputDirectory)
        New-Item -ItemType Directory -Path $resolvedOutput -Force | Out-Null
        $destination = Join-Path $resolvedOutput 'fishcreen.exe'
        $running = @(Get-Process -Name fishcreen -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $destination })
        if ($running.Count -gt 0) {
            throw "fishcreen is running at $destination. Exit it before replacing the executable."
        }
        $backup = $null
        if (Test-Path -LiteralPath $destination) {
            $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
            $backup = "$destination.$stamp.bak"
            [IO.File]::Copy($destination, $backup, $false)
        }
        Copy-Item -LiteralPath $artifact -Destination $destination -Force
        $sourceHash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash
        $deployedHash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
        if ($sourceHash -ne $deployedHash) { throw 'Deployed executable hash mismatch.' }
        if ($backup -and (Split-Path -Parent $destination) -eq (Join-Path $projectRoot '.build')) {
            & (Join-Path $projectRoot 'scripts\trim-backups.ps1') -LatestBackup $backup
        }
    }
    Get-Item -LiteralPath $destination | Select-Object FullName,Length,LastWriteTime
    if ($Launch -or $Preview) {
        $argument = if ($Preview) { '--preview' } else { '--settings' }
        Start-Process -FilePath $destination -ArgumentList $argument -WindowStyle Normal
    }
}
finally {
    Pop-Location
}
