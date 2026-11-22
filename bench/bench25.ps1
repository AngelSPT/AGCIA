<#
 bench25.ps1 - medidas de la story 25 sobre el repo de prueba /tmp/dev25r (bench/mk25repo.sh):
   (a) apertura de un .rs de ~1,1 MB en el visor (log `listo para pintar a los X ms`; criterio < 100 ms),
   (b) refresco del árbol tras crear ficheros .rs/.py/.xml/.md (log `refresco ... desde el evento de cambio X ms`; criterio < 1 s)
       y que un fichero ignorado por .gitignore (*.log, target/) NO aparece (`entradas` no crece por ellos).
 Necesita agcia.exe con --features test-hooks. LOCALAPPDATA/AGM_STATE_DIR de prueba y socket dev25b: no toca el estado real.
 Anota la carga del host (CPU total) al empezar y al acabar: el otro Dev puede estar midiendo.
   .\bench25.ps1 -Exe C:\x\agcia.exe -Tag nuevo -Rounds 3
 Salida: bench\results\agm-none-story25-<Tag>.json
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Tag = 'nuevo', [int]$Rounds = 3, [string]$Root = 'C:\Users\angel\dev\dev25-bench', [int]$StepMs = 1200)
$ErrorActionPreference = 'Continue'
function HostLoad { [math]::Round((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average, 1) }
$R = '/tmp/dev25r'
$res = @()
for ($i = 1; $i -le $Rounds; $i++) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = "$StepMs"
  wsl.exe -d Ubuntu -- env BIG=1 bash "/mnt/c/Users/angel/dev/agm-dev25/bench/mk25repo.sh" $R | Out-Null
  $load0 = HostLoad
  $env:AGM_TEST_SCRIPT = 'expand:big,treeopen:big/m1.rs'
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $R, '--socket', 'dev25b', '--session', 'dev25b-0') -PassThru
  try {
    Start-Sleep -Seconds 8
    # (b) ficheros nuevos (2 visibles de cada tipo + 2 ignorados) con marca de tiempo; el log da el retardo desde el evento
    wsl.exe -d Ubuntu -- bash -c "cd $R && echo 'fn x(){}' > src/nuevo.rs && echo 'x=1' > src/nuevo.py && echo '<a/>' > config/nuevo.xml && echo '# n' > docs/nuevo.md && echo l > otro.log && echo t > target/debug/otro.rs" | Out-Null
    Start-Sleep -Seconds 4
  } finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; wsl.exe -d Ubuntu -- tmux -L dev25b kill-server 2>$null }
  $load1 = HostLoad
  $log = Get-Content "$Root\local\agm\logs\agm.log" -Raw
  $open = [regex]::Match($log, 'big/m1\.rs.*?lectura ([\d.]+) ms, primer resaltado ([\d.]+) ms; listo para pintar a los ([\d.]+) ms')
  $ref = [regex]::Matches($log, 'arbol: refresco (\d+) entradas; listado ([\d.]+) ms; desde el evento de cambio ([\d.]+) ms')
  $first = [regex]::Match($log, 'arbol: (\d+) entradas; listado')
  $r = [ordered]@{ round = $i; host_load_start = $load0; host_load_end = $load1;
    visor_1mb_read_ms = [double]$open.Groups[1].Value; visor_1mb_first_hl_ms = [double]$open.Groups[2].Value; visor_1mb_ready_ms = [double]$open.Groups[3].Value;
    arbol_entradas_inicial = $first.Groups[1].Value; refrescos = @($ref | ForEach-Object { [ordered]@{ entradas = $_.Groups[1].Value; listado_ms = [double]$_.Groups[2].Value; desde_evento_ms = [double]$_.Groups[3].Value } }) }
  $res += $r
  ($r | ConvertTo-Json -Compress -Depth 4)
}
$out = "$PSScriptRoot\results\agm-none-story25-$Tag.json"
$res | ConvertTo-Json -Depth 5 | Set-Content $out -Encoding UTF8
"escrito $out"
