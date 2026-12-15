[CmdletBinding()]
param(
    [switch]$NoBuild,
    [string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location -LiteralPath $projectRoot
try {
    & cargo fmt --manifest-path desktop/Cargo.toml --check
    if ($LASTEXITCODE -ne 0) { throw 'Rust formatting check failed.' }
    & cargo test --manifest-path desktop/Cargo.toml --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed.' }
    if (-not $NoBuild) {
        if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
            $OutputDirectory = Join-Path $projectRoot ('bin\fishcreen-validation-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
        }
        if (Test-Path -LiteralPath $OutputDirectory) { throw 'Validation output must be a new directory; refusing to overwrite it.' }
        & (Join-Path $projectRoot 'build.ps1') -OutputDirectory $OutputDirectory
        if ($LASTEXITCODE -ne 0) { throw 'Release-mode validation build failed.' }
    }
    Write-Host 'All requested checks passed. No installed program was replaced or launched.'
}
finally { Pop-Location }
