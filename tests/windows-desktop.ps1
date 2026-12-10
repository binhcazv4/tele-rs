param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference = 'Stop'
$bin = (Resolve-Path $Binary).Path
$base = Join-Path ([IO.Path]::GetTempPath()) ("bg-pr3a-layout-" + [Guid]::NewGuid())
$data = Join-Path $base 'data'
$profiles = Join-Path $base 'profiles'
$profile = Join-Path $profiles 'recognized'
$fixture = Join-Path $profile 'Telegram.exe'
New-Item -ItemType Directory -Path (Join-Path $profile 'tdata') -Force | Out-Null
function Invoke-App {
    [string[]] $command = $args
    Write-Host "Fixture command: $command"
    $stdout = Join-Path $base 'cli.stdout'
    $stderr = Join-Path $base 'cli.stderr'
    $cliArgs = @('--data-dir', ('"{0}"' -f $data)) + $command
    $process = Start-Process -FilePath $bin -ArgumentList $cliArgs -PassThru `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    if (!$process.WaitForExit(45000)) {
        Stop-Process -Id $process.Id -Force
        throw "Fixture CLI timed out: $command"
    }
    if ($process.ExitCode -ne 0) {
        $detail = Get-Content -Raw $stderr
        $result = Get-Content -Raw $stdout
        throw "BG_PR3A command failed: $command. $detail $result"
    }
    Get-Content -Raw $stdout | ConvertFrom-Json -NoEnumerate
}
try {
    $source = Join-Path $base 'Fixture.cs'
    @'
using System;
using System.Drawing;
using System.Windows.Forms;
public static class Fixture {
    [STAThread] public static void Main() {
        var window = new Form { Text="BG fixture group", Width=420, Height=320,
           StartPosition=FormStartPosition.CenterScreen, BackColor=Color.White };
        var label = new Label { Dock=DockStyle.Top, Height=100, BackColor=Color.MidnightBlue,
           ForeColor=Color.White, Text="BG_PR3A Desktop fixture" };
        window.Controls.Add(label);
        Application.Run(window);
    }
}
'@ | Set-Content $source
    $csc = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    Write-Host "Compiling the WinForms fixture"
    & $csc /nologo /target:winexe "/out:$fixture" /r:System.Windows.Forms.dll /r:System.Drawing.dll $source
    if ($LASTEXITCODE -ne 0) { throw 'Could not build Win32 window fixture' }
    $null = Invoke-App status
    Write-Host 'Creating the SQLite fixture'
    @'
from pathlib import Path
import json, sqlite3, sys
root, profiles = map(Path, sys.argv[1:])
conf = root / "config.toml"
text = conf.read_text(encoding="utf-8")
text = text.replace('profiles_directory = ""', f'profiles_directory = {json.dumps(str(profiles))}')
text = text.replace('auto_arrange = true', 'auto_arrange = false')
text = text.replace('width_px = 900', 'width_px = 400').replace('height_px = 700', 'height_px = 300')
conf.write_text(text, encoding="utf-8")
with sqlite3.connect(root / "state.db") as db:
    db.execute("INSERT INTO accounts(id,source,title,username) VALUES (31,?,'Test profile','')",
               (str(profiles / "recognized" / "session.session"),))
    db.execute("INSERT INTO groups(id,input,peer,title,membership) VALUES (1,'https://t.me/bgfixture',-55,'BG fixture group','member')")
    db.execute("INSERT INTO group_permissions(group_id,account,scope,approved_at) VALUES (1,31,'fixture','2026-01-01')")
'@ | python - $data $profiles
    if ($LASTEXITCODE -ne 0) { throw 'Could not create Desktop fixture data' }
    $opened = Invoke-App open-windows --account 31
    if ($opened[0].state -ne 'started') { throw "Did not start fixture: $($opened | ConvertTo-Json -Compress)" }
    Start-Sleep -Milliseconds 1000
    $reused = Invoke-App open-windows --account 31
    if ($reused[0].state -ne 'reused') { throw 'Did not reuse the same fixture' }
    $placed = Invoke-App arrange-windows --account 31
    if ($placed[0].state -ne 'complete') { throw "Arrange failed: $($placed | ConvertTo-Json -Compress)" }
    $capture = Invoke-App test capture --account 31 --link https://t.me/bgfixture/42 --confirm-visible
    if (!(Test-Path $capture.path) -or $capture.message -ne 42) { throw 'Missing native capture' }
    $closed = Invoke-App close-windows --confirm
    if ($closed[0].state -ne 'complete') { throw "Could not request close: $($closed | ConvertTo-Json -Compress)" }
    Write-Output 'Win32 fixture passed launch, reuse, arrange, PrintWindow capture and normal close'
} finally {
    # Clean up this test's own fixture with its normal window-close operation.
    Get-Process -Name Telegram -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $fixture } |
        ForEach-Object { [void]$_.CloseMainWindow(); [void]$_.WaitForExit(2000) }
    Remove-Item -LiteralPath $base -Recurse -Force
}
