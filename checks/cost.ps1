# What each part of it costs once it runs, with the real records, on a hidden desktop: powershell -File checks\cost.ps1
param([string] $Exe, [int] $After = 15, [int] $For = 30)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mine-context-cost-$PID"
$d = New-Object Desk
try {
  $only = { param($p) '{' + ((@('speed', 'system', 'limits', 'today') | Where-Object { $_ -notin $p } | ForEach-Object { "`"$_`":false" }) -join ',') + '}' }
  $sets = [ordered]@{ all = '{}'; none = (& $only @()); pc = (& $only @('system')); limits = (& $only @('limits')); counts = (& $only @('speed', 'today')) }
  $run = foreach ($k in $sets.Keys) {
    $a = "$tmp\$($k -replace ' ')"; [void][IO.Directory]::CreateDirectory($a); [IO.File]::WriteAllText("$a\settings.json", $sets[$k])
    @{ name = $k; q = Get-Process -Id ($d.Start($Exe, "`"--data=$a`"")) }
  }
  Start-Sleep $After
  foreach ($r in $run) { $r.q.Refresh(); $r.start = $r.q.TotalProcessorTime; $r.t = [Diagnostics.Stopwatch]::StartNew() }
  Start-Sleep $For
  foreach ($r in $run) {
    $r.q.Refresh(); $c = ($r.q.TotalProcessorTime - $r.start).TotalMilliseconds / $r.t.ElapsedMilliseconds * 100
    '{0,-8} first {1,5:n0} ms   then {2:n2}% of one core   private {3:n1} MB (most {4:n1})   handles {5}' -f $r.name, $r.start.TotalMilliseconds, $c, ($r.q.PrivateMemorySize64 / 1MB), ($r.q.PeakPagedMemorySize64 / 1MB), $r.q.HandleCount
  }
} finally { $d.Dispose(); Start-Sleep -Milliseconds 200; if (Test-Path $tmp) { [IO.Directory]::Delete($tmp, $true) } }
