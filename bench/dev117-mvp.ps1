<#
 mvp.ps1 - escenario MVP del PRD s.5 y NFR-7 (story 15) con la app REAL, sin tocar sesiones del usuario.
 Estado de prueba: bench\mvp-state.json (PRD s.5: 3 proyectos = 2 WSL + 1 Windows, 10 paneles `claude`: 4+3+3; la carpeta Windows
 es <Dir>\c, que el script crea), socket tmux propio (-Socket), AGM_STATE_DIR y LOCALAPPDATA propios (carpeta -Dir). Pasos:
   1. arranque inicial (crea las 10 sesiones), 2. -Reps reaperturas: NFR-7 = ms desde CreateProcess hasta el ultimo de los 10
   "contenido visible" del log + mismos PID de panel (sesiones vivas) + state.json identico,
   3. reinicio simulado de WSL = `tmux -L <socket> kill-server` (NUNCA `wsl --shutdown`): reapertura, deben recrearse las 10 sesiones
   (log "se recrea ... --continue"), y se mide la restauracion.
 Salida: <OutDir>\agm-none-restore-<Variant>.json (+ resumen por consola; lineas FAIL y codigo de salida != 0 si algo falla).
 Tras recuperar se cuentan los `claude` en marcha dentro de WSL (script por stdin, `bash -s`) y el script FALLA (exit 1) si son < 10.
 -InjectNoClaude: autoprueba del recuento; sustituye el proceso de un panel (respawn-pane -k, solo en el socket de prueba) por `sleep` y el script debe terminar en FAIL.
 Uso: .\mvp.ps1 -Exe C:\...\agcia.exe [-Reps 5] [-Socket dev16m] [-Dir C:\...\mvp] [-Variant dev16] [-InjectNoClaude]
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Reps = 5, [string]$Socket = 'mvpm', [string]$Dir = 'C:\Users\angel\dev\agm-mvp',
      [string]$Variant = 'local', [string]$OutDir = "$PSScriptRoot\results", [switch]$NoCleanup, [switch]$InjectNoClaude,
      [string]$Cmd = 'claude')   # story 117: -Cmd sustituye el `cmd` de los 10 paneles (cierre v1.7: sustituto de claude, sin sesiones reales; con -Cmd distinto no se exige recuperacion `claude --continue`)   # -NoCleanup deja el estado y las 10 sesiones vivas (startup.ps1/ram.ps1 con ese estado)
. "$PSScriptRoot\common.ps1"
if (-not $PSBoundParameters.ContainsKey('OutDir')) { $OutDir = Join-Path $PSScriptRoot 'results' }   # $PSScriptRoot puede estar vacio en el valor por defecto del param
$ErrorActionPreference = 'Continue'
$fails = 0
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
$log = "$Dir\la\agm\logs\agm.log"
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
# Script multilinea por stdin (`bash -s`): evita que wsl.exe/bash -c mutilen `$(...)` y comillas. El `#` final absorbe el CR que
# PowerShell 5.1 anade al canalizar a un ejecutable nativo.
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
# N. de paneles del socket con un `claude` hijo del shell del panel (o el propio proceso del panel).
function CountClaude { [int](WslS @"
n=0
for p in `$(tmux -L $Socket list-panes -a -F '#{pane_pid}'); do
  if pgrep -P "`$p" -f claude >/dev/null || [ "`$(cat /proc/`$p/comm)" = claude ]; then n=`$((n+1)); fi
done
echo `$n
"@) }
function Pids { ((Wsl "tmux -L $Socket list-panes -a -F '#{session_name}=#{pane_pid}' 2>/dev/null") -split "`n" | Where-Object { $_ } | Sort-Object) -join ' ' }
function Prep { Remove-Item "$Dir\la" -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$Dir\la", "$Dir\c" | Out-Null
  $winC = "$Dir\c"; $wslC = '/mnt/' + $winC.Substring(0, 1).ToLower() + $winC.Substring(2).Replace('\', '/')   # C:\x\c -> /mnt/c/x/c (S19)
  $st = (Get-Content "$PSScriptRoot\mvp-state.json" -Raw).Replace('@SOCK@', $Socket).Replace('@WINC_JSON@', $winC.Replace('\', '\\')).Replace('@WSLC@', $wslC)
  $st = $st.Replace('"cmd": "claude"', '"cmd": "' + $Cmd + '"')
  [IO.File]::WriteAllText("$Dir\state.json", $st.TrimStart([char]0xFEFF), (New-Object Text.UTF8Encoding $false)) }
function Run-App([int]$wait = 30) {
  $env:AGM_STATE_DIR = $Dir; $env:LOCALAPPDATA = "$Dir\la"; New-Item -ItemType Directory -Force "$Dir\la" | Out-Null
  Remove-Item $log -ErrorAction SilentlyContinue
  $t0 = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $p = Start-Process $Exe -PassThru
  $dl = (Get-Date).AddSeconds($wait); $n = 0; $last = 0
  while ((Get-Date) -lt $dl) { Start-Sleep -Milliseconds 20
    $l = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'contenido visible' }); $n = $l.Count
    if ($n -ge 10) { $last = [int64](($l[-1] -replace '^\[(\d+)\].*', '$1')); break } }
  $ms = if ($n -ge 10) { $last - $t0 } else { -1 }
  Start-Sleep -Seconds 2
  return [pscustomobject]@{ p = $p; ms = $ms; visibles = $n }
}
function Close-App($p) {
  $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [void][W32]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
  [void]$p.WaitForExit(8000)
  if (-not $p.HasExited) { Write-Host "AVISO: no salio con WM_CLOSE; se mata el PID $($p.Id)"; Stop-Process -Id $p.Id -Force }
  Get-Process -Id $p.Id -ErrorAction SilentlyContinue | Out-Null
}
try {
  Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket; mkdir -p /tmp/$Socket/a /tmp/$Socket/b /tmp/$Socket/c" | Out-Null
  Prep
  # 1) arranque inicial: crea las sesiones
  $r = Run-App 60; Write-Host ("inicial: visibles={0} ms={1}" -f $r.visibles, $r.ms)
  if ($r.visibles -lt 10) { Fail "arranque inicial: solo $($r.visibles)/10 paneles con contenido" }
  $base = Pids; $nses = @($base -split ' ' | Where-Object { $_ }).Count
  if ($nses -ne 10) { Fail "se esperaban 10 sesiones tmux, hay $nses" }
  Close-App $r.p
  $stateBase = (Get-Content "$Dir\state.json" -Raw) -replace '\s', ''
  # 2) reaperturas: NFR-7 + mismos PID
  $ms = @(); $same = 0; $stateSame = 0
  for ($i = 1; $i -le $Reps; $i++) {
    $r = Run-App 30; $pids = Pids; $st = (Get-Content "$Dir\state.json" -Raw) -replace '\s', ''
    $ok = ($pids -eq $base); if ($ok) { $same++ }; if ($st -eq $stateBase) { $stateSame++ }
    Write-Host ("reapertura {0}: visibles={1} nfr7_ms={2} pids_iguales={3}" -f $i, $r.visibles, $r.ms, $ok)
    if ($r.ms -ge 0) { $ms += $r.ms } else { Fail "reapertura ${i}: sin 10 paneles con contenido en 30 s" }
    if (-not $ok) { Fail "reapertura ${i}: cambiaron los PID de los paneles (sesiones no vivas)" }
    Close-App $r.p
  }
  if ($stateSame -ne $Reps) { Fail "state.json cambio entre reaperturas ($stateSame/$Reps iguales)" }
  # 3) reinicio simulado de WSL: kill-server del socket de PRUEBA
  Wsl "tmux -L $Socket kill-server" | Out-Null; Start-Sleep -Seconds 1
  $after = Pids; if ($after) { Fail "tras kill-server aun hay sesiones: $after" }
  $r = Run-App 60; $rec = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'se recrea .* con `claude --continue`' }).Count
  $newp = Pids; $nn = @($newp -split ' ' | Where-Object { $_ }).Count
  $cmds = Wsl "tmux -L $Socket list-panes -a -F '#{session_name} #{pane_current_command}'"
  Write-Host ("tras kill-server: visibles={0} nfr7_ms={1} recreadas_en_log={2} sesiones={3}" -f $r.visibles, $r.ms, $rec, $nn)
  if ($Cmd -eq 'claude' -and $rec -ne 10) { Fail "recuperacion: $rec/10 paneles recreados con --continue" }
  if ($nn -ne 10) { Fail "recuperacion: $nn/10 sesiones tmux" }
  if ($InjectNoClaude) {   # autoprueba: un panel sin `claude` (el shell relanza claude si se mata, asi que se reemplaza el proceso del panel)
    $pane = (Wsl "tmux -L $Socket list-panes -a -F '#{pane_id}' | head -1").Trim()
    Write-Host "InjectNoClaude: respawn-pane -k $pane con sleep 3600"; Wsl "tmux -L $Socket respawn-pane -k -t $pane 'sleep 3600'" | Out-Null; Start-Sleep -Seconds 2
  }
  $argsOk = CountClaude   # claude es hijo del bash -lc de recuperacion
  Write-Host "paneles con claude en primer plano tras la recuperacion: $argsOk/10"
  if ($Cmd -eq 'claude' -and $argsOk -lt 10) { Fail "recuperacion: solo $argsOk/10 paneles con claude en marcha" }
  $recMs = $r.ms
  Close-App $r.p
  Write-Result $OutDir "agm-none-restore-$Variant.json" 'agm' 'none' 'restore-10' 'ms' $ms ("samples = NFR-7: ms CreateProcess -> ultimo de 10 'contenido visible' (3 proyectos: 2 WSL + 1 Windows, 10 paneles claude, sesiones vivas), n=$Reps. recuperacion tras kill-server (simula reinicio de WSL, NO wsl --shutdown): ms=$recMs, recreadas=$rec/10, sesiones=$nn.") ([ordered]@{
    reps = $Reps; pids_iguales = "$same/$Reps"; state_json_identico = "$stateSame/$Reps"; recovery_ms = $recMs; recovery_recreated = $rec; recovery_sessions = $nn; recovery_panes_with_claude = $argsOk; fails = $fails })
} finally {
  if (-not $NoCleanup) { Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket" | Out-Null }
}
if ($fails -gt 0) { Write-Host "RESUMEN: $fails FAIL"; exit 1 } else { Write-Host "RESUMEN: OK" }
