$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class BGWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
}
'@
$wanted = $env:BG_PR3A_WINDOW_TITLE
$ids = $env:BG_PR3A_WINDOW_PIDS -split ','
$windows = @(Get-Process -Id $ids | Where-Object {
    $_.MainWindowHandle -ne 0 -and
    ($_.MainWindowTitle -ceq $wanted -or $_.MainWindowTitle -ceq "$wanted - Telegram" -or $_.MainWindowTitle -ceq "$wanted – Telegram")
})
if ($windows.Count -ne 1) { throw 'Ambiguous or missing Telegram window' }
$handle = $windows[0].MainWindowHandle
$rect = New-Object BGWindow+Rect
if ([BGWindow]::IsIconic($handle) -or ![BGWindow]::GetWindowRect($handle, [ref]$rect)) { throw 'Window not visible' }
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top
if ($width -lt 160 -or $height -lt 120 -or ($width * $height) -gt 16777216) { throw 'Invalid capture dimensions' }
$bitmap = [System.Drawing.Bitmap]::new($width, $height)
try {
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try { if (![BGWindow]::PrintWindow($handle, $dc, 2)) { throw 'PrintWindow failed' } }
        finally { $graphics.ReleaseHdc($dc) }
    } finally { $graphics.Dispose() }
    $bitmap.Save($env:BG_PR3A_WINDOW_OUTPUT, [Drawing.Imaging.ImageFormat]::Png)
} finally { $bitmap.Dispose() }
