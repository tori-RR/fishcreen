[CmdletBinding()]
param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\desktop\target\release\fishcreen.exe')
)

$ErrorActionPreference = 'Stop'
$path = (Resolve-Path -LiteralPath $Executable).Path
$preview = Start-Process -FilePath $path -ArgumentList '--preview' -WindowStyle Hidden -PassThru
try {
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        $preview.Refresh()
        if ($preview.HasExited) { throw "Preview exited early ($($preview.ExitCode))." }
        # MainWindowHandle excludes hidden windows. A live process alone is insufficient.
        if ($preview.MainWindowHandle -ne 0 -and $preview.MainWindowTitle -like 'fishcreen *' -and $preview.Responding) {
            Write-Output "Hidden startup passed. Visible preview PID $($preview.Id)."
            return
        }
    } while ($timeout.Elapsed.TotalSeconds -lt 10)
    throw 'No visible, responsive fishcreen preview after Hidden startup.'
}
finally {
    # A regression can leave the in-memory preview with no main window to close.
    if (-not $preview.HasExited -and (-not $preview.CloseMainWindow() -or -not $preview.WaitForExit(3000))) {
        if (-not $preview.HasExited) { $preview.Kill() }
    }
    $preview.Dispose()
}
