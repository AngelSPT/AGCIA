<#
 cap124.ps1 - capturas de la story 124 (patrones ocultos por proyecto, "M de N", git.ignored en Claro) con PrintWindow
 (solo la ventana propia). Necesita agcia.exe con --features test-hooks, la escena WSL /tmp/agm-dev124scene/{a,b} (git + target/
 ignorado + *.log; ver scene) y /tmp/agm-dev124iso/agm-helper. Estado/LOCALAPPDATA propios y socket tmux propio s124.
 El estado se conserva entre las escenas de un tema (así se comprueba que los patrones sobreviven a un reinicio).
   .\cap124.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps -Themes dark,light,vscode
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap124", [int]$StepMs = 1500, [string[]]$Themes = @('dark'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
New-Item -ItemType Directory -Force $Out | Out-Null
$R = '/tmp/agm-dev124scene'
$scenes = @(
  @{ k = 'ajustes';  proj = 'a'; s = 'settings,projpatterns,stext:*.log,skey:enter' },
  @{ k = 'arbol-a';  proj = 'a'; s = 'expand:src,treefilter:ta' },
  @{ k = 'arbol-b';  proj = 'b'; s = 'expand:src,treeignored:show' },
  @{ k = 'menu';     proj = 'a'; s = 'treemenu' }
)
foreach ($t in $Themes) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  foreach ($sc in $scenes) {
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s124 kill-server 2>/dev/null; true' | Out-Null
    $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/agm-dev124iso/agm-helper'
    $env:AGM_TEST_STEP_MS = "$StepMs"
    $s = "theme:$t," + $sc.s
    $env:AGM_TEST_SCRIPT = $s
    $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/$($sc.proj)", '--socket', 's124', '--session', 's124-0') -PassThru
    try {
      $n = ([regex]::Matches($s, ',').Count + 2)
      Start-Sleep -Milliseconds ($StepMs * $n + 5000)
      & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "124-$($sc.k)-$t.png")
    } finally {
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
      wsl.exe -d Ubuntu -- bash -c 'tmux -L s124 kill-server 2>/dev/null; true' | Out-Null
    }
  }
  if ($t -eq $Themes[0]) { Get-Content "$Root\state\config.toml" | Set-Content (Join-Path $Out '124-config.toml.txt') }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
