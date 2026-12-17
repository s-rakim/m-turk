# Opens a throwaway Scribe, drags it by the header with the real mouse, checks
# it moved, puts the pointer back and closes it.
$dir = Join-Path $env:TEMP "scribe-drag-test"
Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllText("$dir\app.ron", "{`n    `"scribe-prefs`": `"(version:(3),theme:Light,shape:Rounded)`",`n}")
Add-Type @"
using System; using System.Runtime.InteropServices;
public struct RECT { public int L, T, R, B; }
public struct PT { public int X, Y; }
public static class M {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out PT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
}
"@
$p = Start-Process "$PSScriptRoot\..\target\release\scribe.exe" -ArgumentList @("--profile", "`"$dir`"") -PassThru
Start-Sleep 4; $p.Refresh()
$r = New-Object RECT; [M]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
"before: $($r.L),$($r.T)  size $($r.R - $r.L)x$($r.B - $r.T)"
$home0 = New-Object PT; [M]::GetCursorPos([ref]$home0) | Out-Null
$x = $r.L + [int](($r.R - $r.L) * 0.55); $y = $r.T + [int](($r.B - $r.T) * 0.11)
[M]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 150
[M]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
for ($i = 1; $i -le 20; $i++) { [M]::SetCursorPos($x + 8 * $i, $y + 4 * $i) | Out-Null; Start-Sleep -Milliseconds 25 }
Start-Sleep -Milliseconds 150
[M]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 300
[M]::SetCursorPos($home0.X, $home0.Y) | Out-Null
$r2 = New-Object RECT; [M]::GetWindowRect($p.MainWindowHandle, [ref]$r2) | Out-Null
"after:  $($r2.L),$($r2.T)  moved by $($r2.L - $r.L),$($r2.T - $r.T) (pointer moved 160,80)"
$p.CloseMainWindow() | Out-Null; Start-Sleep 1; if (-not $p.HasExited) { $p.Kill() }
