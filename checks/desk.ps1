# Dot-source: a desktop of its own that is never shown, programs on it, and a hand to look at them and click with.
# Windows PowerShell 5.1.
Add-Type -ReferencedAssemblies System.Drawing, System.Core -TypeDefinition @'
using System; using System.Collections.Generic; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public class Desk : IDisposable {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string a, desk, b; public int x, y, w, h, c, d, e, f; public short show, g; public IntPtr r, i, o, er; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr p, t; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int X, Y; }
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateDesktopW(string n, IntPtr a, IntPtr b, uint f, uint access, IntPtr s);
  [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr h);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr a, IntPtr b, bool inh, uint fl, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr h, uint c);
  [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, Each f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint ms, out IntPtr r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr h, int i);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  IntPtr desk; string name; List<PI> all = new List<PI>();
  public Desk() { SetProcessDpiAwarenessContext((IntPtr)(-4)); name = "mine-context-" + System.Diagnostics.Process.GetCurrentProcess().Id + "-" + Environment.TickCount; desk = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x1FF, IntPtr.Zero); if (desk == IntPtr.Zero) throw new Exception("no desktop"); }
  public int Start(string exe, string args) {
    SI si = new SI(); si.cb = Marshal.SizeOf(si); si.desk = "WinSta0\\" + name; PI pi;
    if (!CreateProcessW(null, new StringBuilder("\"" + exe + "\" " + args), IntPtr.Zero, IntPtr.Zero, false, 0x08000000, IntPtr.Zero, System.IO.Path.GetDirectoryName(exe), ref si, out pi)) throw new Exception("start " + Marshal.GetLastWin32Error());
    all.Add(pi); return pi.pid;
  }
  public bool Runs(int pid) { foreach (PI p in all) if (p.pid == pid) return WaitForSingleObject(p.p, 0) != 0; return false; }
  public void Kill(int pid) { foreach (PI p in all) if (p.pid == pid) { TerminateProcess(p.p, 1); WaitForSingleObject(p.p, 3000); } }
  T On<T>(Func<T> f) { T r = default(T); Exception x = null; Thread t = new Thread(() => { try { SetThreadDesktop(desk); r = f(); } catch (Exception e) { x = e; } }); t.Start(); t.Join(); if (x != null) throw x; return r; }
  public IntPtr Window(int pid) { return On(() => { IntPtr found = IntPtr.Zero; int best = -1; EnumDesktopWindows(desk, (h, l) => { int p; GetWindowThreadProcessId(h, out p); if (p == pid && (GetWindowLongW(h, -20) & 0x80) == 0 && GetWindow(h, 4) == IntPtr.Zero) { RECT q; GetWindowRect(h, out q); int a = (q.R - q.L) * (q.B - q.T) + (IsWindowVisible(h) ? 1 << 26 : 0); if (a > best) { best = a; found = h; } } return true; }, IntPtr.Zero); return found; }); }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  // A menu (#32768) or a tip (tooltips_class32) it shows now.
  public IntPtr Popup(int pid, string kind, bool hidden = false) { return On(() => { IntPtr found = IntPtr.Zero; EnumDesktopWindows(desk, (h, l) => { int p; GetWindowThreadProcessId(h, out p); StringBuilder c = new StringBuilder(64); GetClassNameW(h, c, 64); if (p == pid && (hidden || IsWindowVisible(h)) && c.ToString() == kind) found = h; return true; }, IntPtr.Zero); return found; }); }
  public int[] Rect(IntPtr h) { return On(() => { RECT r; GetWindowRect(h, out r); return new[] { r.L, r.T, r.R, r.B }; }); }
  public bool Seen(IntPtr h) { return On(() => IsWindowVisible(h)); }
  public bool OnTop(IntPtr h) { return On(() => (GetWindowLongW(h, -20) & 8) != 0); }
  // Whether `a` is right behind `b`, of those that can be seen.
  public bool Behind(IntPtr a, IntPtr b) { return On(() => { IntPtr h = b; do h = GetWindow(h, 2); while (h != IntPtr.Zero && !IsWindowVisible(h)); return h == a; }); }
  public long Send(IntPtr h, uint m, long w, long l) { return On(() => { IntPtr r; return SendMessageTimeoutW(h, m, (IntPtr)w, (IntPtr)l, 2, 3000, out r) == IntPtr.Zero ? -999 : r.ToInt64(); }); }
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  public void Post(IntPtr h, uint m, long w, long l) { On(() => PostMessageW(h, m, (IntPtr)w, (IntPtr)l)); }
  public void Move(IntPtr h, int x, int y, int w, int hh) { On(() => SetWindowPos(h, IntPtr.Zero, x, y, w, hh, 0x14)); }
  public void Show(IntPtr h, int c) { On(() => ShowWindow(h, c)); }
  public void Click(IntPtr h, int x, int y) { long l = (long)(y << 16 | x & 0xffff); Send(h, 0x200, 0, l); Send(h, 0x201, 1, l); Send(h, 0x202, 0, l); }
  public string Shot(IntPtr h, string path) { return On(() => { RECT r; GetWindowRect(h, out r); int w = r.R - r.L, k = r.B - r.T; if (w <= 0 || k <= 0) return "no size"; using (Bitmap b = new Bitmap(w, k)) { using (Graphics g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); bool ok = PrintWindow(h, dc, 0); g.ReleaseHdc(dc); if (!ok) return "not printed"; } b.Save(path, ImageFormat.Png); } return w + "x" + k; }); }
  public void Dispose() { foreach (PI p in all) { TerminateProcess(p.p, 1); CloseHandle(p.p); CloseHandle(p.t); } CloseDesktop(desk); }
}
'@

# A Claude Code folder with conversations in it. Each: name, status, tokens (-1: compacted, -2: no answer yet, -3: no log), minutes ago, model.
# They are "open" for as long as the programs in $Pids run.
function New-Home([string] $Dir, [object[]] $Talks, [int[]] $Pids) {
  $utf = New-Object Text.UTF8Encoding $false
  $c = Join-Path $Dir '.claude'
  if (Test-Path "$c\sessions") { [IO.Directory]::GetFiles("$c\sessions") | ForEach-Object { [IO.File]::Delete($_) } }
  [void][IO.Directory]::CreateDirectory("$c\sessions"); [void][IO.Directory]::CreateDirectory("$c\projects\C--work")
  $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  for ($i = 0; $i -lt $Talks.Count; $i++) {
    $t = $Talks[$i]; $p = Get-Process -Id $Pids[$i]; $id = "talk-$i"
    $since = $now - 60000 * $t[3]
    $note = @{ pid = $p.Id; sessionId = $id; cwd = 'C:\work'; procStart = "$($p.StartTime.ToFileTimeUtc())"; kind = 'interactive'; name = $t[0]; status = $t[1]; statusUpdatedAt = $since; updatedAt = $since }
    [IO.File]::WriteAllText("$c\sessions\$($p.Id).json", (ConvertTo-Json $note -Compress), $utf)
    $say = { param($n) '{"type":"assistant","isSidechain":false,"effort":"xhigh","message":{"model":"' + $t[4] + '","usage":{"input_tokens":2,"cache_read_input_tokens":' + $n + ',"output_tokens":5}}}' + "`n" }
    $text = switch ($t[2]) { -1 { (& $say 366000) + '{"type":"system","subtype":"compact_boundary","isSidechain":false,"compactMetadata":{"postTokens":40000}}' + "`n" } -2 { "{`"type`":`"user`"}`n" } -3 { $null } default { & $say $t[2] } }
    if ($null -ne $text) { [IO.File]::WriteAllText("$c\projects\C--work\$id.jsonl", $text, $utf) }
  }
}

Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
// Databases as AGY and OpenCode keep them, made with the library Windows has.
public class Base {
  [DllImport("winsqlite3.dll")] static extern int sqlite3_open_v2(byte[] name, out IntPtr db, int flags, IntPtr v);
  [DllImport("winsqlite3.dll")] static extern int sqlite3_exec(IntPtr db, byte[] sql, IntPtr f, IntPtr a, IntPtr e);
  [DllImport("winsqlite3.dll")] static extern int sqlite3_close(IntPtr db);
  static byte[] Utf(string s) { return Encoding.UTF8.GetBytes(s + "\0"); }
  public static void Do(string path, string sql) { IntPtr db; if (sqlite3_open_v2(Utf(path), out db, 6, IntPtr.Zero) != 0) throw new Exception("open"); int r = sqlite3_exec(db, Utf(sql), IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); sqlite3_close(db); if (r != 0) throw new Exception("sql " + r); }
  static void Num(List<byte> to, ulong n) { while (n > 127) { to.Add((byte)(n | 128)); n >>= 7; } to.Add((byte)n); }
  static byte[] I(int f, long v) { var b = new List<byte>(); Num(b, (ulong)f << 3); Num(b, (ulong)v); return b.ToArray(); }
  static byte[] B(int f, params byte[][] parts) { var all = new List<byte>(); foreach (var p in parts) all.AddRange(p); var b = new List<byte>(); Num(b, (ulong)f << 3 | 2); Num(b, (ulong)all.Count); b.AddRange(all); return b.ToArray(); }
  static string Hex(byte[] b) { return BitConverter.ToString(b).Replace("-", ""); }
  // One answer of AGY's.
  public static string Agy(int i, long at, int written, int seconds) {
    byte[] g = B(1, B(4, I(2, 1000), I(3, written), I(5, 60000)), B(11, I(1, 1)), B(12, I(1, seconds - 1)), B(19, Encoding.UTF8.GetBytes("gemini-4-neon")), B(21, Encoding.UTF8.GetBytes("Gemini Neon (High)")));
    var whole = new List<byte>(g); whole.AddRange(B(2, new byte[] { (byte)i }));
    return "insert into gen_metadata values(" + i + ", x'" + Hex(whole.ToArray()) + "', 0); insert into steps values(" + i + ", 15, x'" + Hex(B(8, I(1, at / 1000))) + "');";
  }
}
'@

# What the AIs keep of today in such a folder: `$Answers` of each of `$Of` (claude, codex, agy, opencode), up to now.
function New-Records([string] $Dir, [int] $Answers, [string[]] $Of) {
  $utf = New-Object Text.UTF8Encoding $false
  $now = [DateTime]::UtcNow; $iso = { param($t) $t.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'") }
  $ms = { param($t) [long] ($t - (New-Object DateTime 1970, 1, 1, 0, 0, 0, ([DateTimeKind]::Utc))).TotalMilliseconds }
  $n = @($Answers..1 | ForEach-Object { @{ i = $Answers - $_; from = $now.AddSeconds(-20 * $_); out = [int] (800 + 300 * [Math]::Sin($_) + 9 * ($_ % 7)) } })
  if ($Of -contains 'claude') {
    [void][IO.Directory]::CreateDirectory("$Dir\.claude\projects\C--other")
    $l = foreach ($a in $n) {
      '{"type":"user","message":{"role":"user","content":"x"},"timestamp":"' + (& $iso $a.from) + '"}'
      '{"type":"assistant","effort":"xhigh","timestamp":"' + (& $iso $a.from.AddSeconds(8)) + '","message":{"id":"m' + $a.i + '","model":"claude-opus-5-6","usage":{"input_tokens":2,"cache_read_input_tokens":200000,"output_tokens":' + $a.out + '}}}'
    }
    [IO.File]::WriteAllText("$Dir\.claude\projects\C--other\today.jsonl", ($l -join "`n") + "`n", $utf)
  }
  if ($Of -contains 'codex') {
    $c = "$Dir\.codex\sessions\$([DateTime]::Now.ToString('yyyy\\MM\\dd'))"; [void][IO.Directory]::CreateDirectory($c); $all = 0; $written = 0
    $l = foreach ($a in $n) {
      $t = & $iso $a.from; $e = & $iso $a.from.AddSeconds(18); $all += 57000; $written += $a.out
      '{"timestamp":"' + $t + '","type":"event_msg","payload":{"type":"task_started"}}'
      '{"timestamp":"' + $t + '","type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"xhigh"}}'
      '{"timestamp":"' + $e + '","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":' + $all + ',"output_tokens":' + $written + '}}}}'
      '{"timestamp":"' + $e + '","type":"event_msg","payload":{"type":"task_complete","duration_ms":18000}}'
    }
    [IO.File]::WriteAllText("$c\r.jsonl", ($l -join "`n") + "`n", $utf)
  }
  if ($Of -contains 'agy') {
    $c = "$Dir\.gemini\antigravity-cli\conversations"; [void][IO.Directory]::CreateDirectory($c)
    # Long ago: it steps back.
    [Base]::Do("$c\a.db", 'create table gen_metadata(idx integer primary key, data blob, size integer); create table steps(idx integer primary key, step_type integer, metadata blob);' + (($n | ForEach-Object { [Base]::Agy($_.i, (& $ms $_.from.AddMinutes(-40)), $_.out, 11) }) -join ''))
  }
  if ($Of -contains 'opencode') {
    $c = "$Dir\.local\share\opencode"; [void][IO.Directory]::CreateDirectory($c)
    [Base]::Do("$c\opencode.db", 'create table session_message(id text primary key, type text, time_created integer, data text);' + (($n | ForEach-Object { $f = & $ms $_.from; "insert into session_message values('$($_.i)', 'assistant', $f, '{`"time`":{`"created`":$f,`"streamed`":$($f + 7000)},`"model`":{`"id`":`"deepseek-v4.1-flash`",`"variant`":`"low`"},`"tokens`":{`"input`":9000,`"output`":$($_.out),`"reasoning`":0,`"cache`":{`"read`":256,`"write`":0}}}');" }) -join ''))
  }
}

# The list of notes of the conversations in C:\work, so many bytes long, and the notes themselves: name, bytes.
function New-Rules([string] $Dir, [int] $Size, [object[]] $Notes) {
  $c = "$Dir\.claude\projects\C--work\memory"; [void][IO.Directory]::CreateDirectory($c)
  [IO.File]::WriteAllText("$c\MEMORY.md", 'x' * $Size)
  foreach ($n in $Notes) { [IO.File]::WriteAllText("$c\$($n[0])", 'x' * $n[1]) }
}

function Wait-For([scriptblock] $Until, [int] $Ms = 5000) {
  # Not `$w`: what is waited for sees this function's names before its own.
  $clockOfWaitFor = [Diagnostics.Stopwatch]::StartNew()
  while ($clockOfWaitFor.ElapsedMilliseconds -lt $Ms) { if (& $Until) { return $true }; Start-Sleep -Milliseconds 40 }
  return $false
}
