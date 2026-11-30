<#
 cap115.ps1 - capturas y verificacion de la story 115 (pestanas con nombre y color, terminales renombrados) con PrintWindow
 (solo la ventana propia). Necesita agcia.exe con --features test-hooks.
   .\cap115.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps [-Case shots|persist|edit|menu]
 AGM_STATE_DIR y LOCALAPPDATA temporales, socket tmux propio s115, helper desactivado (AGM_TEST_HELPER_MISSING), SIEMPRE --cmd bash.
 Sin portapapeles, sin Notepad, sin tocar config/log/estado reales.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [ValidateSet('shots', 'persist', 'edit', 'menu')][string]$Case = 'shots', [string]$Root = "$env:TEMP\agm-cap115", [int]$StepMs = 1500, [string[]]$Themes = @('dark', 'light', 'vscode'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s115scene'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R/api $R/web $R/docs $R/infra; true" | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
function Kill-Tmux { wsl.exe -d Ubuntu -- bash -c 'tmux -L s115 kill-server 2>/dev/null; true' | Out-Null }
function Run([string]$script, [string]$theme, [string]$shot = '', [switch]$KeepState, [switch]$Persist) {
  if (-not $KeepState) { Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue }
  New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  # Persist: sin argumentos de CLI (con --cmd/--cwd/--socket la pestana es efimera y no se guarda); cmd y socket salen de
  # config.toml (cmd = bash: nunca claude).
  if (-not $KeepState) { [IO.File]::WriteAllText("$Root\state\config.toml", "theme = `"$theme`"`r`n" + $(if ($Persist) { "cmd = `"bash`"`r`nsocket = `"s115`"`r`n" } else { '' })) }
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $script
  $argv = if ($Persist) { if ($KeepState) { @() } else { @('--open', "$R/api", '--open', "$R/web", '--open', "$R/docs", '--open', "$R/infra") } } else { @('--cmd', 'bash', '--cwd', "$R/api", '--socket', 's115', '--session', 's115-0') }
  $p = if ($argv.Count) { Start-Process -FilePath $Exe -ArgumentList $argv -PassThru } else { Start-Process -FilePath $Exe -PassThru }
  try {
    $n = ([regex]::Matches($script, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 5000)
    if ($shot) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $shot }
    "VIVO=$(-not $p.HasExited)"
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  }
  Get-ChildItem "$Root\local" -Recurse -Filter agm.log | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern 'script: renamestate|panic|ERROR' | ForEach-Object { $_.Line } }
}
$scene = "open:$R/web,open:$R/docs,open:$R/infra,activate:0,plus,plus,tabname:0:Backend API,tabcolor:0:0,tabcolor:1:5,tabname:2:Documentacion,tabcolor:2:3,tabcolor:3:6,paneedit:1:build,paneedit:2:bash 7,renamestate"
try {
  Kill-Tmux
  if ($Case -eq 'shots') {
    foreach ($t in $Themes) { Run "theme:$t,$scene" $t (Join-Path $Out "115-pestanas-$t.png"); Kill-Tmux }
  }
  if ($Case -eq 'edit') {
    foreach ($t in $Themes) { Run "theme:$t,$scene,renametab:1,renametext:Frontend,renamestate" $t (Join-Path $Out "115-edicion-$t.png"); Kill-Tmux }
  }
  if ($Case -eq 'menu') {
    foreach ($t in $Themes) { Run "theme:$t,$scene,tabmenu:1" $t (Join-Path $Out "115-menu-$t.png"); Kill-Tmux }
  }
  if ($Case -eq 'persist') {
    # AC1: dos arranques con el MISMO estado; el segundo no reaplica nada y vuelca lo restaurado.
    Run "activate:0,plus,plus,tabname:0:Backend API,tabcolor:0:0,tabcolor:1:5,tabname:2:Documentacion,tabcolor:2:3,tabcolor:3:6,paneedit:1:build,paneedit:2:bash 7,renamestate" 'dark' -Persist
    Start-Sleep 2
    Get-Content "$Root\state\state.json" | Select-String -Pattern '"name"|"color"|"label"|"num"' | ForEach-Object { $_.Line.Trim() }
    Run 'renamestate' 'dark' (Join-Path $Out '115-reinicio-dark.png') -KeepState -Persist
  }
} finally { Kill-Tmux; Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue }
