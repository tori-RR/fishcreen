[CmdletBinding()]
param([string]$OutputDirectory = (Join-Path $PSScriptRoot '..\assets'))

$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot '..\desktop\Cargo.toml'
& cargo run --manifest-path $manifest --locked --example icons -- $OutputDirectory
if ($LASTEXITCODE -ne 0) { throw 'Icon generation failed.' }
Get-Item -LiteralPath (Join-Path $OutputDirectory 'fishcreen.png'), (Join-Path $OutputDirectory 'fishcreen.ico'), (Join-Path $OutputDirectory 'fishcreen-dark.ico') |
    Select-Object FullName, Length
