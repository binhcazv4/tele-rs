$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class BGControl {
 [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left,Top,Right,Bottom;}
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int code);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
}
'@
try { [void][BGControl]::SetProcessDpiAwarenessContext([IntPtr](-4)) } catch {}
function Box($rect) { @{x=$rect.Left;y=$rect.Top;width=$rect.Width;height=$rect.Height} }
$mode = $env:BG_WINDOW_MODE
if ($mode -eq 'monitors') {
 $monitors = @([Windows.Forms.Screen]::AllScreens | ForEach-Object {
  @{name=$_.DeviceName;focused=$_.Bounds.Contains([Windows.Forms.Cursor]::Position);area=(Box $_.WorkingArea)}
 })
 ConvertTo-Json -InputObject $monitors -Depth 4 -Compress
 return
}
$process = Get-Process -Id ([int]$env:BG_WINDOW_PID) -ErrorAction SilentlyContinue
if (!$process -or $process.MainWindowHandle -eq 0) {
 if ($mode -ne 'query') {throw 'Window is unavailable'}
 '[]'
 return
}
$handle = $process.MainWindowHandle
$birth = $process.StartTime.ToUniversalTime().Ticks.ToString().Substring(0,14)
$pidFound = [uint32]0
[void][BGControl]::GetWindowThreadProcessId($handle,[ref]$pidFound)
if ($pidFound -ne $process.Id) {throw 'Window owner changed'}
$rect = New-Object BGControl+Rect
if (![BGControl]::GetWindowRect($handle,[ref]$rect)) {throw 'Cannot determine rectangle'}
if ($mode -eq 'query') {
 $window = @{id=$handle.ToInt64().ToString();pid=$process.Id;birth=$birth;title=$process.MainWindowTitle;
  minimized=[BGControl]::IsIconic($handle);floating=$true;output=[Windows.Forms.Screen]::FromHandle($handle).DeviceName;
  area=@{x=$rect.Left;y=$rect.Top;width=($rect.Right-$rect.Left);height=($rect.Bottom-$rect.Top)}}
 ConvertTo-Json -InputObject @($window) -Depth 4 -Compress
 return
}
if ($env:BG_WINDOW_ID -ne $handle.ToInt64().ToString() -or $env:BG_WINDOW_BIRTH -ne $birth) {throw 'Window identity changed'}
if ($mode -eq 'close') {
 if (![BGControl]::PostMessage($handle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)) {throw 'Close failed'}
} elseif ($mode -eq 'restore') {
 if (![BGControl]::ShowWindowAsync($handle,9)) {throw 'Restore failed'}
} elseif ($mode -eq 'arrange') {
 $area = ConvertFrom-Json $env:BG_WINDOW_AREA
 [void][BGControl]::ShowWindowAsync($handle,9)
 if (![BGControl]::MoveWindow($handle,$area.x,$area.y,$area.width,$area.height,$true)) {throw 'Move failed'}
 Start-Sleep -Milliseconds 150
 if (![BGControl]::GetWindowRect($handle,[ref]$rect)) {throw 'Cannot verify new rectangle'}
 if ([Math]::Abs($rect.Left-$area.x) -gt 4 -or [Math]::Abs($rect.Top-$area.y) -gt 4 -or
     [Math]::Abs(($rect.Right-$rect.Left)-$area.width) -gt 4 -or [Math]::Abs(($rect.Bottom-$rect.Top)-$area.height) -gt 4) {throw 'Window did not accept target geometry'}
} else {throw 'Unsupported action'}
'{"ok":true}'
