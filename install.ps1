# Puts Mine Context on this PC, for this user only: powershell -ExecutionPolicy Bypass -File install.ps1
# One that is running is let run: the new one is used when it is started the next time.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try { cargo build --release; if ($LASTEXITCODE) { throw 'build failed' } } finally { Pop-Location }
$to = "$env:LOCALAPPDATA\Programs\Mine Context"
[void][IO.Directory]::CreateDirectory($to)
$exe = "$to\mine-context.exe"; $old = "$to\mine-context.old.exe"
if (Test-Path $exe) {
  # A file that runs cannot be written over, but it can be given another name.
  if (Test-Path $old) { try { [IO.File]::Delete($old) } catch { $old = "$to\mine-context.old-$(Get-Date -Format yyyyMMddHHmmss).exe" } }
  [IO.File]::Move($exe, $old)
}
[IO.File]::Copy("$PSScriptRoot\target\release\mine-context.exe", $exe)
$shell = New-Object -ComObject WScript.Shell
foreach ($d in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs')) {
  $l = $shell.CreateShortcut("$d\Mine Context.lnk")
  $l.TargetPath = $exe; $l.WorkingDirectory = $to; $l.Description = '열려 있는 Claude 대화의 컨텍스트 보기'; $l.Save()
}
"installed: $exe"
