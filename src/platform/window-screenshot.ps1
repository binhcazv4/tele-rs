$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class BGWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
}
'@
try { [void][BGWindow]::SetProcessDpiAwarenessContext([IntPtr](-4)) } catch {}
$wanted = $env:BG_PR3A_WINDOW_TITLE
$ids = $env:BG_PR3A_WINDOW_PIDS -split ','
$windows = @(Get-Process -Id $ids | Where-Object {
    $_.MainWindowHandle.ToInt64().ToString() -eq $env:BG_PR3A_WINDOW_HANDLE -and
    $_.StartTime.ToUniversalTime().Ticks.ToString().Substring(0,14) -eq $env:BG_PR3A_WINDOW_BIRTH -and
    ($_.MainWindowTitle -ceq $wanted -or $_.MainWindowTitle -ceq "$wanted - Telegram" -or $_.MainWindowTitle -ceq "$wanted – Telegram")
})
if ($windows.Count -ne 1) { throw 'Ambiguous or missing Telegram window' }
$handle = $windows[0].MainWindowHandle
$rect = New-Object BGWindow+Rect
if ([BGWindow]::IsIconic($handle) -or ![BGWindow]::GetWindowRect($handle, [ref]$rect)) { throw 'Window not visible' }
$original = $rect
$initialWidth = $rect.Right - $rect.Left
$initialHeight = $rect.Bottom - $rect.Top
$desiredWidth = [int]$env:BG_PR3A_WINDOW_WIDTH
$desiredHeight = [int]$env:BG_PR3A_WINDOW_HEIGHT
$work = [Windows.Forms.Screen]::FromHandle($handle).WorkingArea
$moved = $false
try {
    if (![BGWindow]::IsZoomed($handle) -and $desiredWidth -le $work.Width -and $desiredHeight -le $work.Height -and
        ($desiredWidth -ne $initialWidth -or $desiredHeight -ne $initialHeight)) {
        $x = [Math]::Max($work.Left, [Math]::Min($original.Left, $work.Right - $desiredWidth))
        $y = [Math]::Max($work.Top, [Math]::Min($original.Top, $work.Bottom - $desiredHeight))
        $moved = [BGWindow]::MoveWindow($handle, $x, $y, $desiredWidth, $desiredHeight, $true)
        if ($moved) { Start-Sleep -Milliseconds 300 }
    }
    $windows[0].Refresh()
    if ($windows[0].MainWindowHandle -ne $handle -or
        ($windows[0].MainWindowTitle -cne $wanted -and $windows[0].MainWindowTitle -cne "$wanted - Telegram" -and
         $windows[0].MainWindowTitle -cne "$wanted – Telegram")) { throw 'Target window changed' }
    if (![BGWindow]::GetWindowRect($handle, [ref]$rect)) { throw 'Missing actual window dimensions' }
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
} finally {
    if ($moved -and $env:BG_PR3A_WINDOW_RESTORE -eq '1') {
        $windows[0].Refresh()
        if ($windows[0].MainWindowHandle -eq $handle -and
            ![BGWindow]::MoveWindow($handle,$original.Left,$original.Top,$initialWidth,$initialHeight,$true)) {throw 'Restore geometry failed'}
    }
}
