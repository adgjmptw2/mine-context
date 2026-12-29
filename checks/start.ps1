# How long from starting it until it is seen, with the real conversations, on a hidden desktop: powershell -File checks\start.ps1
param([string] $Exe, [int] $Times = 6)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mine-context-start-$PID"
$d = New-Object Desk
try {
  $all = foreach ($i in 1..$Times) {
    $w = [Diagnostics.Stopwatch]::StartNew()
    $p = $d.Start($Exe, "`"--data=$tmp\$i`"")
    while (!$d.Seen($d.Window($p)) -and $w.ElapsedMilliseconds -lt 5000) { Start-Sleep -Milliseconds 5 }
    $w.ElapsedMilliseconds; $d.Kill($p)
  }
  "ms until seen: $($all -join ', ')"
} finally { $d.Dispose(); if (Test-Path $tmp) { [IO.Directory]::Delete($tmp, $true) } }
