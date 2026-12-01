<#
 dev117-caps.ps1 - Story 117 (cierre v1.7): capturas QA de CADA pantalla en CADA tema (Oscuro, Claro, VS Code) con PrintWindow
 (solo la ventana propia; sin entrada fisica, sin traerla al frente). Basado en cap37.ps1.
 Necesita agcia.exe con --features test-hooks (v1.7) y `bash bench/dev117-caps.sh prep` ya ejecutado en WSL (proyectos de ejemplo en
 /tmp/agm-d117cap y helper AISLADO con HOME falso y un `claude` de mentira: nunca el hook.sock real ni sesiones/uso reales).
 Estado/LOCALAPPDATA propios (-Root) y socket tmux propio d117capt. NO captura «Uso» (leeria ~/.claude real) ni el Panel con datos reales:
 el Panel se alimenta con hooks de prueba al helper aislado.
   .\dev117-caps.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps -Wsl /home/angel/.../bench/dev117-caps.sh [-Only 06-ajustes] [-Themes dark,light]
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Wsl, [string[]]$Only = @(), [string]$Root = "$env:TEMP\agm-d117-cap",
  [int]$StepMs = 1500, [string[]]$Themes = @('dark', 'light', 'vscode'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/agm-d117cap'
# nombre, cwd, script (AGM_TEST_SCRIPT, sin el paso de tema), env extra, espera extra (ms), alimentar hooks
$sc = @(
  @{ n = '01-pestanas-paneles'; cwd = "$R/agcia"; s = "split:h:bash,split:v:bash,open:$R/odoo-erp,open:$R/portal-web,activate:0,tabname:0:agcia-dev,tabcolor:0:3,type:git log --oneline\r" },
  @{ n = '02-arbol-visor'; cwd = "$R/viewer"; s = 'expand:src,expand:src/modelo,expand:config,expand:docs,treeopen:src/modelo/cancion.rs' },
  @{ n = '03-editor'; cwd = "$R/viewer"; s = 'expand:src,treeopen:src/main.rs,edit,ecursor:12:5,etype:// editado en v1.7' },
  @{ n = '04-paleta'; cwd = "$R/viewer"; s = 'expand:src,palette:cancion' },
  @{ n = '05-paleta-comandos'; cwd = "$R/viewer"; s = 'cpalette:tema' },
  @{ n = '06-ajustes'; cwd = "$R/viewer"; s = 'settings' },
  @{ n = '07-manual'; cwd = "$R/viewer"; s = 'manual' },
  @{ n = '08-manual-busqueda'; cwd = "$R/viewer"; s = 'manual,manualbuscar:tema' },
  @{ n = '09-ayuda'; cwd = "$R/viewer"; s = 'help' },
  @{ n = '10-menu-archivo'; cwd = "$R/viewer"; s = 'menu' },
  @{ n = '11-arbol-filtro'; cwd = "$R/viewer"; s = 'expand:src,treefilter:mod,focustree' },
  @{ n = '12-arbol-menu'; cwd = "$R/viewer"; s = 'expand:src,treemenu' },
  @{ n = '13-menu-pestana'; cwd = "$R/agcia"; s = 'tabmenu:0' },
  @{ n = '14-panel-global-bandeja'; cwd = "$R/agcia"; s = "open:$R/odoo-erp,open:$R/portal-web,panel"; feed = $true; wait = 6000 },
  @{ n = '15-panel-global-vacio'; cwd = "$R/agcia"; s = 'panel' },
  @{ n = '16-vacio-sin-proyectos'; cwd = "$R/vacio"; s = 'close:0' },
  @{ n = '17-vacio-helper-no-instalado'; cwd = "$R/viewer"; s = 'sizes'; env = @{ AGM_TEST_HELPER_MISSING = '1' } },
  @{ n = '18-dialogo-cerrar-con-proceso'; cwd = "$R/agcia"; s = 'type:sleep 600\r,closereq:0' }
)
$Only = @($Only | ForEach-Object { $_ -split "," } | Where-Object { $_ })
if ($Only.Count) { $sc = @($sc | Where-Object { $Only -contains $_.n }) }
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($t in $Themes) { foreach ($c in $sc) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L d117capt kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = "$R/agm-helper"
  $s = "theme:$t," + $c.s
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $s
  Remove-Item Env:AGM_TEST_HELPER_MISSING -ErrorAction SilentlyContinue
  if ($c.env) { foreach ($k in $c.env.Keys) { Set-Item -Path "Env:$k" -Value $c.env[$k] } }
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $c.cwd, '--socket', 'd117capt', '--session', 'd117capt-0') -PassThru
  try {
    Start-Sleep -Seconds 4
    if ($c.feed) { (& wsl.exe -d Ubuntu -- bash $Wsl feed) | Out-Host }
    $n = ([regex]::Matches($s, ',').Count + 2); $extra = if ($c.wait) { $c.wait } else { 0 }
    Start-Sleep -Milliseconds ($StepMs * $n + 2500 + $extra)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$($c.n)-$t.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c "tmux -L d117capt kill-server 2>/dev/null; pkill -f '$R/agm-helper.real' 2>/dev/null; true" | Out-Null
    Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'paso desconocido|panic|ERROR' | Select-Object -First 5 | ForEach-Object { "  log[$($c.n)-$t]: $($_.Line)" }
  }
} }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
