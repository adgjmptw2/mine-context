# How long it takes to be gone, and whether it opens when it is started again at once: powershell -File checks\close.ps1
param([string] $Exe, [int] $Times = 5, [string] $User)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mine-context-close-$PID"
$d = New-Object Desk
try {
  foreach ($how in 'cross', 'WM_CLOSE') {
    $all = foreach ($i in 1..$Times) {
      $p = $d.Start($Exe, "`"--data=$tmp`""); $null = Wait-For { $d.Seen($d.Window($p)) }; $w = $d.Window($p); Start-Sleep -Milliseconds 300
      $c = [Diagnostics.Stopwatch]::StartNew()
      if ($how -eq 'cross') { $d.Click($w, 340 - 8 - 16, 18) } else { $null = $d.Send($w, 0x10, 0, 0) }
      while ($d.Runs($p) -and $c.ElapsedMilliseconds -lt 8000) { Start-Sleep -Milliseconds 5 }
      $c.ElapsedMilliseconds
    }
    "$how, ms until gone: $($all -join ', ')"
  }
} finally { $d.Dispose(); Start-Sleep -Milliseconds 100; if (Test-Path $tmp) { [IO.Directory]::Delete($tmp, $true) } }
