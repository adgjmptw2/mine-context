# What it does, tried on a hidden desktop: powershell -File checks\moves.ps1 [-Only own,beside,news]
param([string] $Exe, [string[]] $Only = @('own', 'beside', 'news'))
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\desk.ps1"
if (!$Exe) { $Exe = "$PSScriptRoot\..\target\release\mine-context.exe" }
$Exe = (Resolve-Path $Exe).Path
$Only = $Only -split ','
$tmp = Join-Path ([IO.Path]::GetTempPath()) "mine-context-moves-$PID"
[void][IO.Directory]::CreateDirectory($tmp)
$script:bad = 0
function Check([string] $What, [bool] $Ok, $Seen = '') { if ($Ok) { "ok    $What" } else { $script:bad++; "WRONG $What  $Seen" } }
$d = New-Object Desk
$o = 'claude-opus-5-6'
$cmd = "$env:SystemRoot\System32\cmd.exe"
function Open([string] $Data, [string] $User) {
  $p = $d.Start($Exe, "`"--data=$Data`" `"--user=$User`"")
  $null = Wait-For { $d.Seen($d.Window($p)) }
  $p
}
function Settings([string] $Data) { [IO.File]::ReadAllText("$Data\settings.json") | ConvertFrom-Json }
function Drag($W, [int] $X, [int] $Y, [int] $Wide, [int] $High) {
  $null = $d.Send($W, 0x231, 0, 0); $d.Move($W, $X, $Y, $Wide, $High); $null = $d.Send($W, 0x232, 0, 0)
}
$same = { param($a, $b) "$a" -eq "$b" }
try {
  $two = @(@('하나', 'idle', 100000, 1, $o), @('둘', 'busy', 200000, 1, $o))
  if ($Only -contains 'own') {
    $h = "$tmp\own"; $a = "$h\data"
    New-Home $h $two @($d.Start($cmd, '/k'), $d.Start($cmd, '/k'))
    $p = Open $a $h; $w = $d.Window($p); $r = $d.Rect($w)
    Check 'it opens 340 wide, as high as its rows' (($r[2] - $r[0]) -eq 340 -and ($r[3] - $r[1]) -eq 212) "$r"
    Check 'over all others at first' $d.OnTop($w)
    Drag $w 60 70 340 212
    Check 'where it was put is kept' (& $same (Settings $a).at (60, 70)) (Settings $a)
    Drag $w 60 70 420 212
    $s = Settings $a
    Check 'its width is kept, its height still goes by its rows' ($s.width -eq 420 -and $null -eq $s.height) $s
    Drag $w 60 70 420 300
    Check 'then its height too' ((Settings $a).height -eq 300) (Settings $a)
    $d.Move($w, 100, 90, 420, 300)
    Check 'moved with the keys or by another program: that is kept too' (Wait-For { & $same (Settings $a).at (100, 90) }) (Settings $a)
    $d.Show($w, 6); $d.Show($w, 9)
    Check 'taken down and up again it did not move' ((& $same (Settings $a).at (100, 90)) -and (& $same $d.Rect($w) (100, 90, 520, 390))) "$(Settings $a) $($d.Rect($w))"
    Drag $w 1700 70 420 300
    Check 'let go half off the screen it comes back onto it' (Wait-For { $r = $d.Rect($w); ($r[0] % 1920) + 420 -le 1920 }) "$($d.Rect($w))"
    Drag $w 60 70 420 300
    $d.Click($w, 420 - 8 - 80, 18)
    Check 'the pin lets it go under others' (!$d.OnTop($w) -and !(Settings $a).on_top) (Settings $a)
    $q = $d.Start($Exe, "`"--data=$a`" `"--user=$h`"")
    Check 'started again there is still one' (Wait-For { !$d.Runs($q) })
    $d.Show($w, 6)
    $q = $d.Start($Exe, "`"--data=$a`" `"--user=$h`"")
    Check 'and it comes back up' ((Wait-For { !$d.Runs($q) }) -and (Wait-For { & $same $d.Rect($w) (60, 70, 480, 370) })) "$($d.Rect($w))"
    $d.Click($w, 420 - 8 - 16, 18)
    Check 'the cross ends it, at once' (Wait-For { !$d.Runs($p) } 500)
    $p = Open $a $h; $w = $d.Window($p)
    Check 'the next time it is there again, as large' (& $same $d.Rect($w) (60, 70, 480, 370)) "$($d.Rect($w))"
    Check 'and still under others' (!$d.OnTop($w))
    $d.Kill($p)
    [IO.File]::WriteAllText("$a\settings.json", '{"at":[-9000,50]}')
    $p = Open $a $h; $r = $d.Rect($d.Window($p))
    Check 'put where no screen is any more it is seen all the same' ($r[0] -ge 0 -and $r[1] -ge 0) "$r"
    $d.Kill($p)
  }
  if ($Only -contains 'beside') {
    $h = "$tmp\beside"; $a = "$h\data"; [void][IO.Directory]::CreateDirectory($a)
    New-Home $h $two @($d.Start($cmd, '/k'), $d.Start($cmd, '/k'))
    [IO.File]::WriteAllText("$a\settings.json", '{"beside":true,"at":[20,500]}')
    $p = Open $a $h; $w = $d.Window($p)
    Check 'no terminal: where it was put' (& $same $d.Rect($w) (20, 500, 360, 712)) "$($d.Rect($w))"
    # A window of another program by the terminal's name (this one's own: moved as by hand, else it goes back by itself).
    [IO.File]::Copy($Exe, "$tmp\mine-native.exe", $true)
    $t = $d.Start("$tmp\mine-native.exe", "`"--data=$tmp\t`" `"--user=$tmp\none`"")
    $null = Wait-For { $d.Seen($d.Window($t)) }; $tw = $d.Window($t)
    $d.Click($tw, 340 - 8 - 80, 18)
    $d.Move($tw, 500, 100, 800, 600)
    Check 'a terminal opens: next to it' (Wait-For { & $same $d.Rect($w) (1304, 100, 1644, 312) }) "$($d.Rect($w))"
    Check 'right behind it, not over everything' ((Wait-For { $d.Behind($w, $tw) }) -and !$d.OnTop($w))
    $d.Move($tw, 300, 150, 800, 180)
    Check 'it goes along, no higher than it is' (Wait-For { & $same $d.Rect($w) (1104, 150, 1444, 330) }) "$($d.Rect($w))"
    Drag $tw 1000 150 900 600
    Check 'no room at its right: at its left' (Wait-For { & $same $d.Rect($w) (656, 150, 996, 362) }) "$($d.Rect($w))"
    $d.Show($tw, 6)
    Check 'minimized: it goes too' (Wait-For { !$d.Seen($w) })
    $d.Show($tw, 9)
    Check 'and comes back' (Wait-For { $d.Seen($w) -and (& $same $d.Rect($w) (656, 150, 996, 362)) }) "$($d.Rect($w))"
    $d.Show($tw, 3)
    Check 'maximized: not on it but where it was put, over all others' (Wait-For { (& $same $d.Rect($w) (20, 500, 360, 712)) -and $d.OnTop($w) }) "$($d.Rect($w))"
    $d.Show($tw, 9)
    Check 'and back next to it' (Wait-For { (& $same $d.Rect($w) (656, 150, 996, 362)) -and !$d.OnTop($w) }) "$($d.Rect($w))"
    Drag $w 660 155 340 212
    Check 'a slip of the hand does not part them' (Wait-For { & $same $d.Rect($w) (656, 150, 996, 362) }) "$($d.Rect($w))"
    $d.Show($w, 6); $d.Move($tw, 500, 100, 800, 600); Start-Sleep -Milliseconds 300; $d.Show($w, 9)
    Check 'minimized by itself while the terminal moved: next to it when it is back' (Wait-For { & $same $d.Rect($w) (1304, 100, 1644, 312) }) "$($d.Rect($w))"
    $d.Kill($t)
    Check 'the terminal is closed: where it was put' (Wait-For { $d.Seen($w) -and (& $same $d.Rect($w) (20, 500, 360, 712)) } 6000) "$($d.Rect($w))"
    $t = $d.Start("$tmp\mine-native.exe", "`"--data=$tmp\t`" `"--user=$tmp\none`"")
    $null = Wait-For { $d.Seen($d.Window($t)) }; $tw = $d.Window($t); $d.Move($tw, 500, 100, 800, 600)
    Check 'the next terminal: next to it again' (Wait-For { & $same $d.Rect($w) (1304, 100, 1644, 312) } 6000) "$($d.Rect($w))"
    Drag $w 1400 300 340 212
    Check 'taken away it stays there' ((& $same $d.Rect($w) (1400, 300, 1740, 512)) -and !(Settings $a).beside) "$($d.Rect($w)) $(Settings $a)"
    $d.Kill($p); $d.Kill($t)
  }
  if ($Only -contains 'news') {
    $h = "$tmp\news"; $a = "$h\data"
    $x = $d.Start($cmd, '/k'); $y = $d.Start($cmd, '/k'); $z = $d.Start($cmd, '/k')
    New-Home $h $two @($x, $y)
    $p = Open $a $h; $w = $d.Window($p); $q = Get-Process -Id $p
    $high = { $r = $d.Rect($w); $r[3] - $r[1] }
    New-Home $h ($two + , @('셋', 'idle', -3, 0, $o)) @($x, $y, $z)
    Check 'another conversation: one row more' (Wait-For { (& $high) -eq 282 }) (& $high)
    $d.Move($w, 700, 300, 340, 282)
    $d.Kill($x)
    Check 'one that ended is gone though its note is still there' (Wait-For { (& $high) -eq 212 }) (& $high)
    Check 'and it is still where it was moved to' (& $same $d.Rect($w) (700, 300, 1040, 512)) "$($d.Rect($w))"
    $n = $q.HandleCount
    $before = $d.Shot($w, "$tmp\a.png"); $f = [IO.File]::ReadAllBytes("$tmp\a.png")
    [IO.File]::AppendAllText("$h\.claude\projects\C--work\talk-1.jsonl", '{"type":"assistant","isSidechain":false,"message":{"model":"claude-opus-5-6","usage":{"input_tokens":350000}}}' + "`n")
    Check 'a new answer is seen' (Wait-For { $null = $d.Shot($w, "$tmp\b.png"); "$([IO.File]::ReadAllBytes("$tmp\b.png"))" -ne "$f" })
    $d.Kill($y); $d.Kill($z)
    Check 'none left: it says so' (Wait-For { (& $high) -eq 140 }) (& $high)
    Start-Sleep 3; $q.Refresh()
    # Some things are loaded once; checks\leaks.ps1 looks longer.
    Check 'it holds on to nothing' ($q.HandleCount -le $n + 15) "$n -> $($q.HandleCount)"
    $d.Kill($p)
  }
} finally { $d.Dispose(); Start-Sleep -Milliseconds 200; [IO.Directory]::Delete($tmp, $true) }
"$script:bad wrong"
exit $script:bad
