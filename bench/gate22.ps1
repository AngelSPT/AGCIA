<#
 gate22.ps1 - puerta de latencia A10 de la story 22 (fuente del terminal: Cascadia Mono vs JetBrainsMono Nerd Font Mono).
 Necesita DOS binarios: -Base (HEAD sin las fuentes) y -New (con ellas), cada uno con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado.
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y sockets propios (dev22*): no toca estado ni sockets reales.
   (-Tag dev22b: prefijo de los JSON/variantes, p. ej. la re-pasada S45 con la variante NL)
   .\gate22.ps1 -What startup -Base C:\x\base\agcia.exe -New C:\x\new\agcia.exe   # NFR-1, rondas alternadas base/new
   .\gate22.ps1 -What latency ...   # NFR-2/3 --bench latency: AGM_TERM_FONT=cascadia / nerd (mismo binario new) + base de control
   .\gate22.ps1 -What ram ...       # Private WS (1 terminal)
   .\gate22.ps1 -What glyph -New ... -Font nerd -Out C:\x\g.png   # captura del prompt con glifos (solo con escritorio libre)
 La agregacion (pooled p50, deltas por ronda) se hizo con un script de Python sobre los JSON de bench/results (`*-dev22-*`).
#>
param([Parameter(Mandatory)][ValidateSet('startup','latency','ram','glyph')][string]$What, [string]$Base, [string]$New,
  [string]$Root = 'C:\Users\angel\dev\dev22-run', [int]$Rounds = 5, [int]$Reps = 5, [int]$N = 200, [int]$First = 1,
  [string]$Font = 'nerd', [string]$Out = '', [string]$GlyphScript = '/tmp/dev22-glyphs.sh', [int]$MinIdleSec = 20, [string]$Tag = 'dev22')
$res = "$PSScriptRoot\results"
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
New-Item -ItemType Directory $env:AGM_STATE_DIR -Force | Out-Null
function Load { (1..3 | ForEach-Object { (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime; Start-Sleep 1 } | Measure-Object -Average).Average }
"carga CPU host antes: {0:N1} %" -f (Load)
switch ($What) {
  'startup' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base','new') {
      $exe = if ($v -eq 'base') { $Base } else { $New }
      & "$PSScriptRoot\startup.ps1" -Exe $exe -ArgList '--cmd','bash','--no-tmux','--socket','dev22s','--ready-file',"$Root\ready-$v.json" -ReadyFile "$Root\ready-$v.json" -Candidate agm -Route none -Variant "$Tag-$v-r$r" -Reps $Reps -ColdIdleSeconds 3 -OutDir $res -Notes "story 22 ($Tag) NFR-1: $v alternado, ronda $r"
    } }
  }
  'latency' {
    $variants = @(@{ name='cascadia'; exe=$New; font='cascadia' }, @{ name='nerd'; exe=$New; font='nerd' }, @{ name='base'; exe=$Base; font='' })
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in $variants) {
      $out = "$res\agm-none-latency-$Tag-$($v.name)-r$r.json"; Remove-Item $out -ErrorAction SilentlyContinue
      if ($v.font) { $env:AGM_TERM_FONT = $v.font } else { Remove-Item env:AGM_TERM_FONT -ErrorAction SilentlyContinue }
      $p = Start-Process -FilePath $v.exe -ArgumentList '--cmd','bash','--no-tmux','--socket','dev22l','--bench','latency','--n',"$N",'--out',$out -PassThru
      $sw = [Diagnostics.Stopwatch]::StartNew()
      while (-not (Test-Path $out) -and $sw.Elapsed.TotalSeconds -lt 150 -and -not $p.HasExited) { Start-Sleep -Milliseconds 500 }
      Start-Sleep -Milliseconds 500
      if (Test-Path $out) { $j = Get-Content $out -Raw | ConvertFrom-Json; "{0} r{1}: n={2} app p50={3} p95={4}" -f $v.name,$r,$j.n,$j.app_p50,$j.app_p95 } else { "{0} r{1}: SIN RESULTADO" -f $v.name,$r }
      if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
      Start-Sleep -Seconds 2
    } }
  }
  'ram' {
    foreach ($r in 1..$Rounds) { foreach ($v in 'base','new') {
      $exe = if ($v -eq 'base') { $Base } else { $New }
      & "$PSScriptRoot\ram.ps1" -Exe $exe -ArgList '--cmd','bash','--no-tmux','--socket','dev22r' -Candidate agm -Route none -Terminals 1 -Variant "$Tag-$v-r$r" -SettleSeconds 60 -OutDir $res
      Start-Sleep -Seconds 3
    } }
  }
  'glyph' {
    Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G22 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static uint FgPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO (LogonUI): no se lanza nada' }
    $idle = [G22]::IdleSec(); $fg0 = [G22]::FgPid()
    if ($idle -lt $MinIdleSec) { throw "el usuario esta usando el equipo (idle $([math]::Round($idle,1)) s): no se lanza nada" }
    $env:AGM_TERM_FONT = $Font
    $p = Start-Process -FilePath $New -ArgumentList '--cmd',"`"bash $GlyphScript`"",'--no-tmux','--socket','dev22g' -PassThru
    try {
      Start-Sleep -Seconds 5
      $fg = [G22]::FgPid()
      if ($fg -ne $p.Id -and $fg -ne $fg0) { throw "el primer plano cambio a pid=$fg; se para" }
      & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out
    } finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  }
}
"carga CPU host despues: {0:N1} %" -f (Load)
