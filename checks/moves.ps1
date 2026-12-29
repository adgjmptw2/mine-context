# What it does, tried on a hidden desktop: powershell -File checks\moves.ps1 [-Only own,top,news]
param([string] $Exe, [string[]] $Only = @('own', 'top', 'news'))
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
# How high it is with two conversations, and what is over them.
$two_rows = 212 + 116
try {
  $two = @(@('하나', 'idle', 100000, 1, $o), @('둘', 'busy', 200000, 1, $o))
  if ($Only -contains 'own') {
    $h = "$tmp\own"; $a = "$h\data"
    New-Home $h $two @($d.Start($cmd, '/k'), $d.Start($cmd, '/k'))
    $p = Open $a $h; $w = $d.Window($p); $r = $d.Rect($w)
    Check 'it opens 340 wide, as high as its rows' (Wait-For { $r = $d.Rect($w); ($r[2] - $r[0]) -eq 340 -and ($r[3] - $r[1]) -eq $two_rows }) "$($d.Rect($w))"
    Check 'over all others at first' $d.OnTop($w)
    Drag $w 60 70 340 $two_rows
    Check 'where it was put is kept' (& $same (Settings $a).at (60, 70)) (Settings $a)
    Drag $w 60 70 420 $two_rows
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
  if ($Only -contains 'top') {
    $h = "$tmp\top"; $a = "$h\data"; [void][IO.Directory]::CreateDirectory($a)
    New-Home $h $two @($d.Start($cmd, '/k'), $d.Start($cmd, '/k'))
    # As earlier versions left it, which could go with a terminal and showed limits.
    [IO.File]::WriteAllText("$a\settings.json", '{"on_top":true,"beside":true,"limits":true,"at":[20,300],"width":340.0,"height":null}')
    $p = Open $a $h; $w = $d.Window($p)
    $at = { param($High) & $same $d.Rect($w) (20, 300, 360, (300 + $High)) }
    Check 'settings of the first version: where it was put' (Wait-For { & $at $two_rows }) "$($d.Rect($w))"
    [IO.File]::Copy($Exe, "$tmp\mine-native.exe", $true)
    $t = $d.Start("$tmp\mine-native.exe", "`"--data=$tmp\t`" `"--user=$tmp\none`"")
    $null = Wait-For { $d.Seen($d.Window($t)) }; $d.Move($d.Window($t), 500, 100, 800, 600); Start-Sleep 3
    Check 'a terminal opens: it stays where it is, over all others' ((& $at $two_rows) -and $d.OnTop($w)) "$($d.Rect($w))"
    $d.Kill($t)
    $d.Click($w, 340 - 8 - 112, 18)
    Check 'folded only the conversations are left' ((Wait-For { & $at 212 }) -and (Settings $a).folded) "$($d.Rect($w)) $(Settings $a)"
    $d.Click($w, 340 - 8 - 112, 18)
    Check 'and unfolded all of it is back' ((Wait-For { & $at $two_rows }) -and !(Settings $a).folded) "$($d.Rect($w))"
    New-Records $h 3 @('claude', 'codex', 'agy')
    Check 'three models answered: two lines of them' (Wait-For { & $at ($two_rows + 96) } 40000) "$($d.Rect($w))"
    Check 'as many are kept for the next time' (Wait-For { (Settings $a).models -eq 3 }) (Settings $a)
    New-Rules $h 5778 @(@('a.md', 3000), @('b.md', 9000), @('c.md', 40))
    $all = $two_rows + 96 + 36 + 24
    Check 'a list of notes: how full it is, and the notes' (Wait-For { & $at $all } 15000) "$($d.Rect($w))"
    $note = 36 + 96 + 88 + 28 + 36 + 12
    $d.Click($w, 100, $note)
    Check 'pressed the notes are unfolded' ((Wait-For { & $at ($all + 3 * 24) }) -and (Settings $a).notes) "$($d.Rect($w))"
    $d.Click($w, 100, $note)
    Check 'and folded again' ((Wait-For { & $at $all }) -and !(Settings $a).notes) "$($d.Rect($w))"
    # Pressed and let go: taken hold of like the title, and nothing hangs.
    $d.Post($w, 0x201, 1, (100 -shl 16) -bor 60); $d.Post($w, 0x202, 0, (100 -shl 16) -bor 60); Start-Sleep -Milliseconds 300
    $d.Click($w, 340 - 8 - 112, 18)
    Check 'a press on the numbers is no harm' (Wait-For { & $at 212 }) "$($d.Rect($w))"
    $d.Click($w, 340 - 8 - 112, 18)
    $d.Kill($p)
    $p = Open $a $h; $w = $d.Window($p); $r = $d.Rect($w)
    Check 'the next time it opens as high as it stays' (($r[3] - $r[1]) -eq $all) "$r"
    $d.Kill($p)
    [IO.File]::WriteAllText("$a\settings.json", '{"at":[20,300],"speed":false,"system":false,"rules":false,"today":false}')
    $p = Open $a $h; $w = $d.Window($p)
    Check 'none of it wanted: as it was before' (& $at 212) "$($d.Rect($w))"
    $d.Kill($p)
    # Folded when it was ended, with only what is read when it can be seen: there is still a button to unfold it.
    [IO.File]::WriteAllText("$a\settings.json", '{"at":[20,300],"speed":false,"today":false,"rules":false,"folded":true}')
    $c = [Diagnostics.Stopwatch]::StartNew(); $p = Open $a $h; $w = $d.Window($p); $took = $c.ElapsedMilliseconds
    Check 'folded it opens as fast' ((& $at 212) -and $took -lt 900) "$took ms $($d.Rect($w))"
    $d.Click($w, 340 - 8 - 112, 18)
    Check 'and can be unfolded' (Wait-For { & $at (212 + 88) }) "$($d.Rect($w))"
    $d.Kill($p)
  }
  if ($Only -contains 'news') {
    $h = "$tmp\news"; $a = "$h\data"
    $x = $d.Start($cmd, '/k'); $y = $d.Start($cmd, '/k'); $z = $d.Start($cmd, '/k')
    New-Home $h $two @($x, $y)
    # The PC's numbers change by themselves: without them a change is an answer's.
    [void][IO.Directory]::CreateDirectory($a); [IO.File]::WriteAllText("$a\settings.json", '{"system":false,"models":0}')
    $p = Open $a $h; $w = $d.Window($p); $q = Get-Process -Id $p
    $high = { $r = $d.Rect($w); $r[3] - $r[1] }
    New-Home $h ($two + , @('셋', 'idle', -3, 0, $o)) @($x, $y, $z)
    Check 'another conversation: one row more' (Wait-For { (& $high) -eq 282 + 28 }) (& $high)
    $d.Move($w, 700, 300, 340, 310)
    $d.Kill($x)
    Check 'one that ended is gone though its note is still there' (Wait-For { (& $high) -eq 212 + 28 }) (& $high)
    Check 'and it is still where it was moved to' (& $same $d.Rect($w) (700, 300, 1040, 540)) "$($d.Rect($w))"
    $n = $q.HandleCount
    $before = $d.Shot($w, "$tmp\a.png"); $f = [IO.File]::ReadAllBytes("$tmp\a.png")
    [IO.File]::AppendAllText("$h\.claude\projects\C--work\talk-1.jsonl", '{"type":"assistant","isSidechain":false,"message":{"model":"claude-opus-5-6","usage":{"input_tokens":350000}}}' + "`n")
    Check 'a new answer is seen' (Wait-For { $null = $d.Shot($w, "$tmp\b.png"); "$([IO.File]::ReadAllBytes("$tmp\b.png"))" -ne "$f" })
    $d.Kill($y); $d.Kill($z)
    Check 'none left: it says so' (Wait-For { (& $high) -eq 124 + 28 }) (& $high)
    Start-Sleep 3; $q.Refresh()
    # Some things are loaded once; checks\leaks.ps1 looks longer.
    Check 'it holds on to nothing' ($q.HandleCount -le $n + 15) "$n -> $($q.HandleCount)"
    $d.Kill($p)
  }
} finally { $d.Dispose(); Start-Sleep -Milliseconds 200; [IO.Directory]::Delete($tmp, $true) }
"$script:bad wrong"
exit $script:bad
