# Two Scribes typing into two browser tabs at the same time, both behind
# Notepad. Uses Edge with a throwaway profile and the helper loaded, and
# reads each tab's text back from its title.
param(
  [string]$Browser = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
  [string]$Here = (Get-Location).Path
)
$ErrorActionPreference = "Stop"
$name = [IO.Path]::GetFileNameWithoutExtension($Browser)
$ext  = Join-Path $Here "chrome-extension"
$prof = Join-Path $env:TEMP "scribe-browser-test"
Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue

function Page($title) {
  $html = "<title>$title</title><textarea id=t autofocus></textarea><script>t.oninput=()=>document.title='$title|'+t.value</script>"
  "data:text/html;base64," + [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($html))
}
function Stop-TestBrowser {
  Get-CimInstance Win32_Process -Filter "Name = '$name.exe'" |
    Where-Object { $_.CommandLine -like "*scribe-browser-test*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
}
function Title($prefix) {
  (Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like "$prefix*" } | Select-Object -First 1).MainWindowTitle
}
# Edge only reports one window title per process, so ask Windows directly.
Add-Type @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Wins {
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb cb, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  public static List<string> All() { var r = new List<string>(); EnumWindows((h, l) => { if (IsWindowVisible(h)) { var s = new StringBuilder(512); GetWindowText(h, s, 512); if (s.Length > 0) r.Add(s.ToString()); } return true; }, IntPtr.Zero); return r; }
}
"@
function Find($prefix) { [Wins]::All() | Where-Object { $_ -like "$prefix*" } | Select-Object -First 1 }

$common = @("--user-data-dir=`"$prof`"", "--no-first-run", "--no-default-browser-check",
  "--disable-features=DisableLoadExtensionCommandLineSwitch", "--load-extension=`"$ext`"")
Start-Process $Browser -ArgumentList ($common + @("--new-window", (Page "DocA"))) | Out-Null
Start-Sleep 5
Start-Process $Browser -ArgumentList ($common + @("--new-window", (Page "DocB"))) | Out-Null
Start-Sleep 3
"windows: $(Find 'DocA') / $(Find 'DocB')"

$pad = Start-Process notepad -PassThru
Start-Sleep 2

$jobs = @()
foreach ($doc in "DocA", "DocB") {
  $txt = Join-Path $env:TEMP "scribe-$doc.txt"
  Set-Content $txt -NoNewline -Value "This is $doc, typed alongside the other one."
  $err = Join-Path $env:TEMP "scribe-$doc.err"
  $jobs += Start-Process (Join-Path $Here "scribe.exe") -PassThru -RedirectStandardError $err -ArgumentList @(
    "--file", "`"$txt`"", "--window", $doc, "--wpm", "300", "--jitter", "0", "--countdown", "0")
}
$t0 = Get-Date
$jobs | Wait-Process -Timeout 90
"both finished in $([int]((Get-Date) - $t0).TotalSeconds)s"
foreach ($doc in "DocA", "DocB") {
  Get-Content (Join-Path $env:TEMP "scribe-$doc.err") | Select-String "locked|scribe:" | ForEach-Object { "  $doc says: $_" }
}
"tab A: $(Find 'DocA|')"
"tab B: $(Find 'DocB|')"
Stop-Process -Id $pad.Id -ErrorAction SilentlyContinue
Stop-TestBrowser
