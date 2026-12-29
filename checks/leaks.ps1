# Whether it holds on to more and more: hundreds of moves, conversations that come and go, answers.
# powershell -File checks\leaks.ps1
param([string] $Exe)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mine-context-leaks-$PID"
[void][IO.Directory]::CreateDirectory($tmp)
$d = New-Object Desk
$o = 'claude-opus-5-6'
try {
  $cmd = "$env:SystemRoot\System32\cmd.exe"
  $pids = @(1..3 | ForEach-Object { $d.Start($cmd, '/k') })
  $three = @(@('하나', 'idle', 100000, 1, $o), @('둘', 'busy', 200000, 1, $o), @('셋', 'idle', 90000, 0, $o))
  New-Home $tmp $three $pids
  $p = $d.Start($Exe, "`"--data=$tmp\data`" `"--user=$tmp`"")
  $null = Wait-For { $d.Seen($d.Window($p)) }; $w = $d.Window($p); $q = Get-Process -Id $p
  $all = foreach ($round in 0..5) {
    if ($round) {
      1..60 | ForEach-Object { $d.Move($w, 100 + $_ * 5, 100 + $_, 340, 282); $null = $d.Send($w, 0x200, 0, (100 -shl 16) -bor $_) }
      1..3 | ForEach-Object {
        New-Home $tmp $three[0..($_ % 2)] $pids; Start-Sleep -Milliseconds 1100
        [IO.File]::AppendAllText("$tmp\.claude\projects\C--work\talk-0.jsonl", '{"type":"assistant","isSidechain":false,"message":{"model":"claude-opus-5-6","usage":{"input_tokens":' + (100000 + $round * 1000 + $_) + '}}}' + "`n")
      }
    }
    Start-Sleep -Milliseconds 1200; $q.Refresh()
    "round $round  handles $($q.HandleCount)  threads $($q.Threads.Count)  MB $([math]::Round($q.PrivateMemorySize64 / 1MB, 1))"
  }
  $all
} finally { $d.Dispose(); Start-Sleep -Milliseconds 200; [IO.Directory]::Delete($tmp, $true) }
