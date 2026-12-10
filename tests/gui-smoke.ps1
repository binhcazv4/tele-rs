param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference = 'Stop'
$folder = Join-Path ([System.IO.Path]::GetTempPath()) ("bg-pr3a-smoke-" + [guid]::NewGuid())
New-Item -ItemType Directory $folder | Out-Null
$process = $null
try {
    $exe = (Resolve-Path $Binary).Path
    $data = Join-Path $folder 'data'
    $process = Start-Process -FilePath $exe -ArgumentList @('--data-dir', ('"{0}"' -f $data)) -PassThru
    for ($attempt = 0; $attempt -lt 60; $attempt++) {
        $process.Refresh()
        if ($process.HasExited) { throw "BG_PR3A exited during GUI startup ($($process.ExitCode))" }
        if ($process.MainWindowTitle -eq 'BG_PR3A' -and (Test-Path (Join-Path $data 'state.db'))) {
            Write-Output 'BG_PR3A GUI window is open and initialized'
            return
        }
        Start-Sleep -Milliseconds 250
    }
    throw 'BG_PR3A did not open a window'
} finally {
    if ($null -ne $process -and !$process.HasExited) {
        Stop-Process -Id $process.Id -Force
        $process.WaitForExit()
    }
    Remove-Item -Recurse -Force $folder
}
