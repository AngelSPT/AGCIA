<#
 cap104.ps1 - capturas de la story 104 (vista Ajustes en los 3 temas) con PrintWindow (solo la ventana propia).
 Necesita agcia.exe con --features test-hooks. El tema inicial sale de un config.toml temporal (también prueba el arranque).
   .\cap104.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps [-Bad]   (-Bad añade valores inválidos: muestra el cuadro de avisos)
 Estado/LOCALAPPDATA propios y socket tmux propio s104; helper desactivado (AGM_TEST_HELPER_MISSING). NO toca el config real.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap104", [int]$StepMs = 1500, [string[]]$Themes = @('dark', 'light', 'vscode'), [string]$Extra = '', [string]$Suffix = 'ajustes', [switch]$Bad)
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s104scene/proj'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R" | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($t in $Themes) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  $cfg = "theme = `"$t`"`r`n"
  if ($Bad) { $cfg += "font_px = 99`r`nhidden_patterns = [`"{a`"]`r`n[keys]`r`npalette = `"Ctrl+??`"`r`n" }
  [IO.File]::WriteAllText("$Root\state\config.toml", $cfg)
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s104 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"
  $s = "settings$Extra"
  $env:AGM_TEST_SCRIPT = $s
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $R, '--socket', 's104', '--session', 's104-0') -PassThru
  try {
    $n = ([regex]::Matches($s, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 5000)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "104-$Suffix-$t.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s104 kill-server 2>/dev/null; true' | Out-Null
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
