# Opens a small text box window, sends it to the background, and has Scribe
# type into it with --window (lock mode). Prints what arrived.
param([string]$Exe = "", [switch]$Minimize)
if (-not $Exe) {
    $Exe = @("$PSScriptRoot\..\target\release\scribe.exe", "$PSScriptRoot\..\scribe.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W { [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); }
"@

$expected = "Hello from Scribe. Typed in the background, one key at a time!`nSecond line, with punctuation: 100% done."
$src = Join-Path $env:TEMP "scribe-lock-src.txt"
[IO.File]::WriteAllText($src, $expected)

$form = New-Object Windows.Forms.Form
$form.Text = "Scribe lock test"
$form.Width = 520; $form.Height = 220
$form.StartPosition = "Manual"; $form.Left = 40; $form.Top = 40
$tb = New-Object Windows.Forms.TextBox
$tb.Multiline = $true; $tb.Dock = "Fill"; $tb.AcceptsReturn = $true
$form.Controls.Add($tb)
$form.Show(); $form.ActiveControl = $tb; $tb.Focus() | Out-Null
[Windows.Forms.Application]::DoEvents()
if ($Minimize) { $form.WindowState = "Minimized" }
[Windows.Forms.Application]::DoEvents()

$p = Start-Process -FilePath $Exe -ArgumentList @("--file", "`"$src`"", "--window", "`"Scribe lock test`"", "--wpm", "400", "--jitter", "10", "--countdown", "0", "--punct-pause", "0") -PassThru -WindowStyle Hidden
$wasForeground = $false
while (-not $p.HasExited) {
    if ([W]::GetForegroundWindow() -eq $form.Handle) { $wasForeground = $true }
    [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 15
}
for ($i = 0; $i -lt 20; $i++) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 }

$got = $tb.Text -replace "`r`n", "`n"
$form.Close()
"exit code      : $($p.ExitCode)"
"minimized      : $([bool]$Minimize)"
"test box was in front at any point: $wasForeground"
"chars expected : $($expected.Length)"
"chars received : $($got.Length)"
"match          : $($got -eq $expected)"
"received text  :"
$got
