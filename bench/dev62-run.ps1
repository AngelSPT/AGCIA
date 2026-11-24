# run62.ps1 - arranca/captura/para una instancia propia de agcia SIN inyectar entrada ni forzar el primer plano.
# Cmd: start <exe> <cwd> [helperbin] | shot <png> | stop | pid | state
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })
$Dir = 'C:\Users\angel\dev\agm-s62-run'; $Sock = 'dev62t'; $PidFile = "$Dir\pid.txt"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Cap62 { [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }
'@
[void][Cap62]::SetProcessDPIAware()
function AppProc { Get-Process -Id ([int](Get-Content $PidFile)) -ErrorAction Stop }
switch ($Cmd) {
  'start' {
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory "$Dir\state", "$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L dev62t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"bash`"`ncwd = '$($A[1])'`nsocket = `"$Sock`"`n" -Encoding ASCII
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"
    if ($A.Count -gt 2 -and $A[2]) { $env:AGM_HELPER_BIN = $A[2] }
    $p = Start-Process -FilePath $A[0] -PassThru
    $p.Id | Set-Content $PidFile
    Start-Sleep -Seconds 4
    "app pid=$($p.Id)"
  }
  'restart' {
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"
    if ($A.Count -gt 1 -and $A[1]) { $env:AGM_HELPER_BIN = $A[1] }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile; Start-Sleep -Seconds 4; "app pid=$($p.Id)"
  }
  'kill' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; 'app cerrada' }
  'shot' {
    $p = AppProc; $p.Refresh(); $h = $p.MainWindowHandle
    $r = New-Object Cap62+R; [void][Cap62]::GetWindowRect($h, [ref]$r)
    $w = $r.r - $r.l; $hh = $r.b - $r.t
    $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
    [void][Cap62]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose()
    $bmp.Save($A[0], [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$($A[0]) ${w}x$hh"
  }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'pid' { (AppProc).Id }
  'state' { Get-Content "$Dir\state\state.json" -Raw }
  'log' { Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 20 } })) }
}
