<#
 nfr7.ps1 - NFR-7 hasta que `claude --continue` este LISTO (story 36, backlog 15 #4). Complementa a mvp.ps1 (que mide hasta
 "contenido visible" de la app, no hasta que claude acepta entrada).
 Todo ocurre dentro de WSL, con un socket tmux propio (-Socket dev36n: NUNCA el -L agm del usuario) y una carpeta de prueba (-Cwd):
   1. Requiere una carpeta de prueba (-Cwd) ya CONFIADA y con una conversacion INTERACTIVA previa (`claude -p` no sirve: `--continue` no la
      encuentra). Una vez a mano: `tmux -L dev36n new -s t1 -c /tmp/dev36n claude`, aceptar la confianza, escribir un prompt corto y /exit.
   2. Cada repeticion: kill-server del socket de prueba; N paneles `bash -lc "claude --continue"` a la vez (-Panes) y, con
      un sondeo de 50 ms de `tmux capture-pane`, anota el instante en que cada panel muestra la caja de entrada de claude
      (-Ready: expresion regular; por defecto el pie `shift+tab to cycle` o `? for shortcuts`).
   3. NFR-7 (listo) = el mayor de los N tiempos (todos los paneles listos), en ms desde justo antes de crear el primer panel.
 Salida: bench\results\agm-none-nfr7-<Variant>.json (samples = ms hasta que el ULTIMO panel esta listo, por repeticion; + por panel).
 Uso: .\nfr7.ps1 -Panes 10 -Reps 5 -Variant dev36-10p
#>
param([int]$Panes = 10, [int]$Reps = 5, [string]$Socket = 'dev36n', [string]$Cwd = '/tmp/dev36n', [string]$Variant = 'dev36',
      [string]$Ready = 'shift\+tab to cycle|\? for shortcuts', [int]$TimeoutSec = 60, [string]$OutDir = "$PSScriptRoot\results", [switch]$KeepSession)
. "$PSScriptRoot\common.ps1"
if (-not $PSBoundParameters.ContainsKey('OutDir')) { $OutDir = Join-Path $PSScriptRoot 'results' }
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
if ($Socket -eq 'agm') { throw 'el socket agm es del usuario' }
$conv = WslS "ls `$HOME/.claude/projects/`$(echo $Cwd | sed 's#[/.]#-#g')/*.jsonl 2>/dev/null | wc -l"
Write-Host "Conversaciones previas en ${Cwd}: $conv"
if ([int]$conv -lt 1) { throw "No hay conversacion previa en ${Cwd}: ver las instrucciones del encabezado" }
$samples = @(); $perPane = @()
for ($r = 1; $r -le $Reps; $r++) {
  $out = WslS @"
tmux -L $Socket kill-server 2>/dev/null; sleep 1
now() { date +%s%N; }
t0=`$(now)
for i in `$(seq 1 $Panes); do tmux -L $Socket new-session -d -s p`$i -x 120 -y 30 -c $Cwd 'bash -lc "claude --continue"'; done
declare -A done
left=$Panes
end=`$((`$(now) + $TimeoutSec * 1000000000))
while [ `$left -gt 0 ] && [ `$(now) -lt `$end ]; do
  for i in `$(seq 1 $Panes); do
    [ -n "`${done[`$i]:-}" ] && continue
    if tmux -L $Socket capture-pane -p -t p`$i 2>/dev/null | grep -Eq '$Ready'; then done[`$i]=`$(( (`$(now) - t0) / 1000000 )); left=`$((left-1)); fi
  done
  sleep 0.05
done
for i in `$(seq 1 $Panes); do echo "p`$i=`${done[`$i]:-TIMEOUT}"; done
if [ -n "$(if ($KeepSession) { 'keep' })" ]; then :; else tmux -L $Socket kill-server 2>/dev/null; fi
"@
  $vals = @($out -split "`n" | Where-Object { $_ -match '^p\d+=' } | ForEach-Object { $_.Split('=')[1].Trim() })
  $bad = @($vals | Where-Object { $_ -notmatch '^\d+$' }).Count
  if ($vals.Count -ne $Panes -or $bad -gt 0) { Write-Host "rep ${r}: FAIL ($bad paneles sin listo en $TimeoutSec s): $($vals -join ' ')"; continue }
  $nums = @($vals | ForEach-Object { [double]$_ })
  $samples += ($nums | Measure-Object -Maximum).Maximum; $perPane += ,$nums
  Write-Host ("rep {0}: ultimo panel listo a {1:N0} ms (primero {2:N0}); {3}" -f $r, $samples[-1], ($nums | Measure-Object -Minimum).Minimum, ($nums -join ' '))
}
if ($samples.Count -eq 0) { Write-Host 'FAIL: ninguna repeticion valida'; exit 1 }
$extra = [ordered]@{ variant = $Variant; panes = $Panes; ready_regex = $Ready; per_pane_ms = $perPane; first_ready_ms = @($perPane | ForEach-Object { ($_ | Measure-Object -Minimum).Minimum }) }
Write-Result $OutDir "agm-none-nfr7-$Variant.json" 'agm' 'none' 'nfr7-ready' 'ms' $samples "NFR-7 hasta que claude --continue esta listo: $Panes paneles simultaneos en tmux propio ($Socket), ms hasta que el ULTIMO muestra la caja de entrada. No incluye la app (mvp.ps1). Story 36." $extra
