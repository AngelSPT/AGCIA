<#
 qa108.ps1 - QA story 108 (paleta completa) en Windows. Necesita agcia.exe con --features test-hooks.
   .\qa108.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps [-Case flow|notree|shots]
 Estado/LOCALAPPDATA propios (temporales), socket tmux propio qa108, helper desactivado. Sin portapapeles. NO toca config/log reales.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Out = "$env:TEMP\agm-qa108-out", [ValidateSet('flow', 'notree', 'shots')][string]$Case = 'flow', [string]$Root = "$env:TEMP\agm-qa108-run", [int]$StepMs = 1200, [string[]]$Themes = @('dark', 'light', 'vscode'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/qa108scene'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R/proj/src; echo 'fn main(){}' > $R/proj/src/main.rs; echo hola > $R/proj/a.txt" | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
function Run([string]$script, [string]$theme = 'dark', [string]$shot = '') {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  [IO.File]::WriteAllText("$Root\state\config.toml", "theme = `"$theme`"`r`n")
  wsl.exe -d Ubuntu -- bash -c 'tmux -L qa108 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $script
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 'qa108', '--session', 'qa108-0') -PassThru
  try {
    $n = ([regex]::Matches($script, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 4000)
    if ($shot) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $shot }
    if (-not $shot) { [void]$p.CloseMainWindow(); Start-Sleep 2 }
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L qa108 kill-server 2>/dev/null; true' | Out-Null
  }
  Get-ChildItem "$Root\local" -Recurse -Filter agm.log | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern 'script:|paleta:|ajustes|panel \d|gate:' | ForEach-Object { $_.Line } }
  '--- config.toml:'; Get-Content "$Root\state\config.toml"
}
try {
  if ($Case -eq 'flow') {
    $s = 'tree,cpalette:tema claro,palettepick,cpalette:terminal siguiente,palettepick,key:escape,sizes,cpalette:ampliar la fuente,palettepick,zoomstate,cpalette:dividir en col,palettepick,sizes,cpalette:recargar el arbol,palettepick,cpalette:ajustes,palettepick,settingsstate,cpalette:tema vs,palettepick,cpalette::5,palettepick,key:escape,tabstate'
    Run $s
  }
  if ($Case -eq 'notree') {
    $s = 'palette:,gate,cpalette:tema,gate,key:escape,gate,panel,cpalette:ajustes,gate,key:escape,settings,cpalette:tema claro,palettepick,gate'
    Run $s
  }
  if ($Case -eq 'shots') {
    foreach ($t in $Themes) {
      Run 'tree,cpalette:te,key:down' $t (Join-Path $Out "108-paleta-$t.png") | Out-Null
    }
  }
} finally { Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue }
