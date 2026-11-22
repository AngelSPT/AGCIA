<#
 qa36-robust.ps1 - QA 36: robustez del parche de vsync (FRAME_LATENCY_WAITABLE_OBJECT). Lanza agcia con estado de prueba y, tras cada
 transicion de ventana, comprueba que sigue PINTANDO con el indicador de qa36-photon.ps1 (tecla real -> cambio de pixeles compuesto por DWM).
 Un fotograma congelado = muestra perdida (-1) o latencia > 100 ms. Transiciones: minimizar/restaurar, ocultar/mostrar, redimensionar en
 rafaga, oclusion total por otra instancia y vuelta, y una segunda instancia en paralelo (estaticos globales por proceso).
 No inyecta si el usuario lleva < 8 s inactivo, si hay LogonUI o si la ventana no esta delante (reintenta).
   .\qa36-robust.ps1 -Exe C:\...\agcia.exe -Variant new [-Flwait 0]
 Bloqueo de pantalla y suspension NO se prueban (bloquear deja la sesion del usuario bloqueada y no se puede desbloquear desde aqui).
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Variant = 'new', [string]$Flwait = '', [int]$N = 12, [string]$Out = "$PSScriptRoot\results",
      [string]$Root = 'C:\Users\angel\dev\qa36-run\robust')
$sv = @{ Exe=$Exe; Variant=$Variant; Flwait=$Flwait; N=$N; Out=$Out; Root=$Root }   # el param() de photon pisa estas variables al cargarlo con punto
. "$PSScriptRoot\qa36-photon.ps1" -LibOnly
$Exe=$sv.Exe; $Variant=$sv.Variant; $Flwait=$sv.Flwait; $N=$sv.N; $Out=$sv.Out; $Root=$sv.Root
Add-Type -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int l,t,r,b; }
[StructLayout(LayoutKind.Sequential)] public struct POINT { public int x,y; }
'@ -Name R36 -Namespace Q -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Out, "$Root\local", "$Root\state", "$Root\local2", "$Root\state2" | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
if ($Flwait) { $env:AGM_FLWAIT = $Flwait } else { Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue }
$report = New-Object System.Collections.Generic.List[string]
function Guard { if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' } }
function Front($h) {
  for ($t = 0; $t -lt 40 -and [FG]::GetForegroundWindow() -ne $h; $t++) { if ([PH36]::IdleSec() -ge 8) { foreach ($a in 1..3) { if ([FG]::Force($h, $a)) { break } } }; Start-Sleep -Milliseconds 500 }
  if ([FG]::GetForegroundWindow() -ne $h) { throw "ventana no delante: $([FG]::Describe([FG]::GetForegroundWindow()))" }
}
function Region($h) { $pt = New-Object Q.R36+POINT; [void][Q.R36]::ClientToScreen($h, [ref]$pt); @(($pt.x + 10), ($pt.y + 126)) }
function Probe($name, $h, $n) {
  Guard; Front $h; $rg = Region $h
  $s = [PH36]::Run($rg[0], $rg[1], 220, 30, $n, 300, 11)
  $ok = @($s | Where-Object { $_ -ge 0 }); $miss = $s.Count - $ok.Count
  $srt = @($ok | Sort-Object); $p50 = if ($srt.Count) { $srt[[int](($srt.Count - 1) * .5)] } else { $null }; $mx = if ($srt.Count) { $srt[-1] } else { $null }
  $line = "{0}: n={1} perdidas={2} primera={3:N1} p50={4:N1} max={5:N1} ms" -f $name, $ok.Count, $miss, $s[0], $p50, $mx
  Write-Host $line; $report.Add($line)
}
$p = Start-Process -FilePath $Exe -ArgumentList '--cmd','bash','--no-tmux','--socket','qa36r' -PassThru
$p2 = $null
try {
  Start-Sleep -Seconds 4
  $h = [FG]::ByPid($p.Id)[0]
  Probe 'base (ventana normal)' $h $N
  # 1. minimizar -> restaurar
  [void][Q.R36]::ShowWindow($h, 6); Start-Sleep -Seconds 3; [void][Q.R36]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300
  Probe 'tras minimizar 3 s y restaurar' $h $N
  [void][Q.R36]::ShowWindow($h, 6); Start-Sleep -Seconds 20; [void][Q.R36]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300
  Probe 'tras minimizar 20 s y restaurar' $h $N
  # 2. ocultar -> mostrar
  [void][Q.R36]::ShowWindow($h, 0); Start-Sleep -Seconds 3; [void][Q.R36]::ShowWindow($h, 5); Start-Sleep -Milliseconds 300
  Probe 'tras ocultar 3 s y mostrar' $h $N
  # 3. redimensionar en rafaga (120 cambios de tamano) y volver al original
  $r = New-Object Q.R36+RECT; [void][Q.R36]::GetWindowRect($h, [ref]$r); $w0 = $r.r - $r.l; $h0 = $r.b - $r.t
  foreach ($i in 1..120) { $w = $w0 - ($i % 12) * 40; $hh = $h0 - ($i % 7) * 30; [void][Q.R36]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, $w, $hh, 0x14); Start-Sleep -Milliseconds 8 }
  [void][Q.R36]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, $w0, $h0, 0x14); Start-Sleep -Milliseconds 500
  Probe 'tras redimensionar en rafaga' $h $N
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Out\agm-robust-$Variant-resize.png" | Out-Null
  # 4. oclusion total por otra instancia y vuelta (la segunda usa estado propio)
  $env:LOCALAPPDATA = "$Root\local2"; $env:AGM_STATE_DIR = "$Root\state2"
  $p2 = Start-Process -FilePath $Exe -ArgumentList '--cmd','bash','--no-tmux','--socket','qa36r2' -PassThru
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  Start-Sleep -Seconds 4
  $h2 = [FG]::ByPid($p2.Id)[0]
  Probe 'segunda instancia delante (la primera detras)' $h2 $N
  Start-Sleep -Seconds 5
  Probe 'primera de nuevo delante tras estar ocluida/detras' $h $N
  Probe 'segunda de nuevo delante (la primera sigue viva detras)' $h2 $N
  $report.Add("procesos: primera responde=$($p.Responding) segunda responde=$($p2.Responding)")
  Write-Host $report[-1]
} finally {
  foreach ($q in @($p, $p2)) { if ($q -and -not $q.HasExited) { Stop-Process -Id $q.Id -Force } }
  Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue
  $report | Set-Content "$Out\agm-robust-$Variant.txt" -Encoding UTF8
}
