<#
 dev32.ps1 - Story 32: arranca agcia con estado/socket propios (dev32t), el helper del worktree aislado y proyectos de prueba, y hace capturas.
 Uso: dev32.ps1 -Cmd <orden> -A 'arg1|arg2'
 Ordenes: start <exe> [wsl|win|winnogit]   (wsl = /tmp/dev32w con git; win = C:\Users\angel\dev\dev32-win; winnogit = idem sin git en el PATH de la app)
          shot <png> | info [n] | fg | stop
 Antes de capturar se exige primer plano = la app (si no, se aborta; no se inyecta entrada).
 Estado: C:\Users\angel\dev\dev32-in, socket dev32t.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '[|,]' })
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class D32 {
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][D32]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\dev32-in'; $Sock = 'dev32t'; $PidFile = "$Dir\pid.txt"
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard {
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
  $h = Win
  if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  $h
}
function Shot([string]$out) {
  $h = Guard; $r = New-Object D32+RECT; [void][D32]::GetClientRect($h, [ref]$r)
  $pt = New-Object D32+POINT; [void][D32]::ClientToScreen($h, [ref]$pt)
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($pt.X, $pt.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b)"
}
switch ($Cmd) {
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $where = if ($A.Count -gt 1) { $A[1] } else { 'wsl' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    $cwd = if ($where -like 'win*') { 'C:\Users\angel\dev\dev32-win' } else { '/tmp/dev32w' }
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = '/tmp/dev32/agm-helper'
    if ($A.Count -gt 3 -and $A[3]) { Copy-Item $A[3] "$Dir\state\state.json" }   # state.json propio (p.ej. tree_hidden)
    if ($A.Count -gt 2 -and $A[2]) { $env:AGM_TEST_SCRIPT = $A[2]; $env:AGM_TEST_STEP_MS = '600' }
    if ($where -eq 'winnogit') { $env:PATH = (($env:PATH -split ';') | Where-Object { $_ -notmatch '\\Git\\' }) -join ';' }
    if ($A.Count -gt 3 -and $A[3]) { $p = Start-Process -FilePath $A[0] -PassThru }   # con state.json propio: sin argumentos
    else { $p = Start-Process -FilePath $A[0] -ArgumentList @('--cmd','bash','--cwd',$cwd,'--socket',$Sock,'--session','dev32t-0') -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) cwd=$cwd"
  }
  'shot' { Shot $A[0] }
  'fg' { "fg=$([FG]::Describe([FG]::GetForegroundWindow())) app=$([FG]::Describe((Win)))" }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) -Encoding UTF8 }
}
