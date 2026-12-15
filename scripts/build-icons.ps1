[CmdletBinding()]
param([string]$OutputDirectory = (Join-Path $PSScriptRoot '..\assets'))

$ErrorActionPreference = 'Stop'
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
# Run from the project root so Cargo reads the project config even when called elsewhere.
Push-Location -LiteralPath (Join-Path $PSScriptRoot '..')
try {
    & cargo run --manifest-path desktop/Cargo.toml --locked --example icons -- $OutputDirectory
    if ($LASTEXITCODE -ne 0) { throw 'Icon generation failed.' }
}
finally { Pop-Location }
Get-Item -LiteralPath (Join-Path $OutputDirectory 'fishcreen.png'), (Join-Path $OutputDirectory 'fishcreen.ico'), (Join-Path $OutputDirectory 'fishcreen-dark.ico') |
    Select-Object FullName, Length
