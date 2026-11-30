<#
 cap109.ps1 - capturas de la story 109 (manual renderizado: indice, busqueda, 3 temas) con PrintWindow (solo la ventana propia).
 Necesita agcia.exe con --features test-hooks. Guion de pruebas -Script (pasos separados por comas); sin portapapeles ni entrada fisica.
   .\cap109.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps -Script 'manual,manualindice:27' -Suffix manual-tablas [-Themes dark,light]
 Estado/LOCALAPPDATA propios (temporales), socket tmux propio s109, helper desactivado. NO toca config/log reales.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Script = 'manual', [string]$Suffix = 'manual', [string]$Root = "$env:TEMP\agm-cap109", [int]$StepMs = 1200, [string[]]$Themes = @('dark', 'light', 'vscode'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s109scene/proj'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R" | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($t in $Themes) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  [IO.File]::WriteAllText("$Root\state\config.toml", "theme = `"$t`"`r`n")
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s109 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $Script
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $R, '--socket', 's109', '--session', 's109-0') -PassThru
  try {
    $n = ([regex]::Matches($Script, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 4000)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "109-$Suffix-$t.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s109 kill-server 2>/dev/null; true' | Out-Null
  }
  Get-ChildItem "$Root\local" -Recurse -Filter agm.log -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern 'script:' | ForEach-Object { $_.Line } }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
