# Pictures of what it looks like, taken on a hidden desktop: powershell -File checks\shots.ps1 -Out <folder> [-Real]
param([Parameter(Mandatory)] [string] $Out, [string] $Exe, [switch] $Real)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
[void][IO.Directory]::CreateDirectory($Out)
$d = New-Object Desk
try {
  $o = 'claude-opus-5-6'
  $sets = [ordered]@{
    many = @(@('마인챗', 'busy', 280967, 0, $o), @('마인터미널', 'waiting', 163827, 3, $o), @('특허놀이터 화면 고치기와 아주 긴 이름의 대화 하나', 'idle', 341200, 47, $o), @('새 노트 앱', 'busy', -1, 1, $o), @('방금 연 것', 'idle', -2, 0, $o), @('옛 모델', 'idle', 88000, 1500, 'claude-sonnet-4-6'))
    three = @(@('컨텍스트 현황 위젯', 'busy', 151000, 0, $o), @('마인챗', 'busy', 280967, 0, $o), @('마인터미널', 'idle', 63827, 12, $o))
    none = @()
  }
  $codex = "$Out\home-three\.codex".ToLower()
  $limits = @(@('claude', 'a', 'five_hour', 78, 1, 2.6), @('claude', 'a', 'weekly', 22, 1, 74), @('codex', $codex, 'five_hour', 12, 140, -1), @('codex', $codex, 'weekly', 19, 140, 146),
    @('agy', 'b', 'five_hour', 99.8, 4, 0.4), @('agy', 'b', 'weekly', 13, 4, 140), @('opencode', 'o', 'five_hour', 0, 1, 4.2), @('opencode', 'o', 'weekly', 2, 1, 120), @('opencode', 'o', 'monthly', 6, 1, 170))
  foreach ($k in $sets.Keys) {
    $pids = @($sets[$k] | ForEach-Object { $d.Start("$env:SystemRoot\System32\cmd.exe", '/k') })
    New-Home "$Out\home-$k" $sets[$k] $pids
    if ($k -eq 'three') { New-Records "$Out\home-$k" 40 $limits }
    $p = $d.Start($Exe, "`"--data=$Out\data-$k`" `"--user=$Out\home-$k`"")
    $null = Wait-For { $d.Seen($d.Window($p)) }
    # Until the graphs have something in them.
    Start-Sleep $(if ($k -eq 'three') { 12 } else { 3 })
    "$k $($d.Shot($d.Window($p), "$Out\$k.png"))"
    if ($k -eq 'three') {
      # There is no mouse on this desktop to rest on a row: the tip is told to come up (TTM_POPUP).
      $w = $d.Window($p); $t = $d.Popup($p, 'tooltips_class32', $true)
      "tools $($d.Send($t, 0x40D, 0, 0))"
      $null = $d.Send($w, 0x200, 0, (100 -shl 16) -bor 60); $null = $d.Send($t, 0x422, 0, 0)
      if (Wait-For { $d.Seen($t) } 1500) { Start-Sleep -Milliseconds 300; "tip $($d.Shot($t, "$Out\tip.png"))" } else { 'no tip' }
      $r = $d.Rect($w)
      foreach ($s in @(600, 560), @(250, 620), @(250, 330), @(340, 200)) { $d.Move($w, $r[0], $r[1], $s[0], $s[1]); Start-Sleep -Milliseconds 200; "wide $($d.Shot($w, "$Out\three-$($s[0])x$($s[1]).png"))" }
      $d.Move($w, $r[0], $r[1], $r[2] - $r[0], $r[3] - $r[1])
      $d.Click($w, 340 - 8 - 112, 18); Start-Sleep -Milliseconds 200; "folded $($d.Shot($w, "$Out\folded.png"))"; $d.Click($w, 340 - 8 - 112, 18)
      $d.Click($w, 340 - 8 - 48, 18)
      if (Wait-For { $d.Popup($p, '#32768') -ne 0 } 3000) { "menu $($d.Shot($d.Popup($p, '#32768'), "$Out\menu.png"))" } else { 'no menu' }
    }
    if ($k -eq 'many') {
      $w = $d.Window($p); $r = $d.Rect($w)
      $d.Move($w, $r[0], $r[1], 250, 330); $null = $d.Send($w, 0x20A, -240 -shl 16, 0); $null = $d.Send($w, 0x200, 0, (150 -shl 16) -bor 60)
      Start-Sleep -Milliseconds 200; "narrow $($d.Shot($w, "$Out\narrow.png"))"
    }
  }
  if ($Real) {
    $p = $d.Start($Exe, "`"--data=$Out\data-real`"")
    $null = Wait-For { $d.Seen($d.Window($p)) }; Start-Sleep 8
    "real $($d.Shot($d.Window($p), "$Out\real.png"))"
  }
} finally { $d.Dispose() }
