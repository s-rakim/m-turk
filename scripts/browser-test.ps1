# End-to-end check of browser lock mode: types into a Chrome or Edge tab that sits
# behind Notepad, then again while the browser is minimized, and reads the result
# back from the tab title.
param(
  [string]$Browser = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
  [string]$Here = (Get-Location).Path
)
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  public static string Title(IntPtr h) { var s = new StringBuilder(512); GetWindowText(h, s, 512); return s.ToString(); }
}
"@

$name = [IO.Path]::GetFileNameWithoutExtension($Browser)
$ext  = Join-Path $Here "chrome-extension"
$prof = Join-Path $env:TEMP "scribe-browser-test"
Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue
$html = "<title>ScribeTest</title><textarea id=t autofocus style='width:600px;height:300px'></textarea><script>t.oninput=()=>document.title='T|'+t.value.replace(/\n/g,'~')</script>"
$url  = "data:text/html;base64," + [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($html))

# Only the browser started with the throwaway profile gets closed at the end.
function Stop-TestBrowser {
  Get-CimInstance Win32_Process -Filter "Name = '$name.exe'" |
    Where-Object { $_.CommandLine -like "*scribe-browser-test*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
}

$browser = Start-Process $Browser -PassThru -ArgumentList @(
  "--user-data-dir=`"$prof`"", "--no-first-run", "--no-default-browser-check",
  "--disable-features=DisableLoadExtensionCommandLineSwitch",
  "--load-extension=`"$ext`"", "--new-window", $url)
Start-Sleep 6

function Win($prefix) {
  Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like "$prefix*" } | Select-Object -First 1
}
$w = Win "ScribeTest"
if (-not $w) { "browser window not found; titles:"; Get-Process $name | Where-Object MainWindowTitle | ForEach-Object MainWindowTitle; Stop-TestBrowser; exit 1 }
"browser window: $($w.MainWindowTitle)"

$pad = Start-Process notepad -PassThru
Start-Sleep 2
"in front before typing: $([W]::Title([W]::GetForegroundWindow()))"

$text1 = Join-Path $env:TEMP "scribe-t1.txt"
Set-Content $text1 -NoNewline -Value "Hello from Scribe.`nLine two: 42 + 7 = 49! (ok)"
$err1 = Join-Path $env:TEMP "scribe-t1.err"
$p = Start-Process (Join-Path $Here "scribe.exe") -PassThru -Wait -RedirectStandardError $err1 -ArgumentList @(
  "--file", "`"$text1`"", "--window", "ScribeTest", "--wpm", "400", "--jitter", "0", "--countdown", "0")
"scribe exit: $($p.ExitCode)"
Get-Content $err1 | Select-Object -Last 4
"in front after typing: $([W]::Title([W]::GetForegroundWindow()))"
Start-Sleep 1
$w = Win "T|"
"tab says: $($w.MainWindowTitle)"

# Round two with the browser minimized.
if ($w) {
  [W]::ShowWindow($w.MainWindowHandle, 6) | Out-Null
  Start-Sleep 1
  $text2 = Join-Path $env:TEMP "scribe-t2.txt"
  Set-Content $text2 -NoNewline -Value " Minimized too."
  $err2 = Join-Path $env:TEMP "scribe-t2.err"
  $p = Start-Process (Join-Path $Here "scribe.exe") -PassThru -Wait -RedirectStandardError $err2 -ArgumentList @(
    "--file", "`"$text2`"", "--window", "T|", "--wpm", "400", "--jitter", "0", "--countdown", "0")
  "scribe exit (minimized): $($p.ExitCode)"
  Get-Content $err2 | Select-Object -Last 3
  Start-Sleep 1
  "tab says: $((Win 'T|').MainWindowTitle)"
}

Stop-Process -Id $pad.Id -ErrorAction SilentlyContinue
Stop-TestBrowser
