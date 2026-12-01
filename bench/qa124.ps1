<#
 qa124.ps1 - QA de la story 124 (ventana propia, sin teclado fisico ni portapapeles; todo por AGM_TEST_SCRIPT).
 Escena WSL /tmp/agm-qa124scene/{pa,b} (proyectos temporales con carpeta logs/ y *.log). Estado/LOCALAPPDATA propios,
 socket tmux propio, --cmd bash.
   .\qa124.ps1 -Exe C:\..\agcia.exe -Out C:\..\caps -Part persist|delete [-Theme dark]
 persist: guarda *.log en pa (Ajustes), reinicia y comprueba que se conserva y que b NO se afecta.
 delete: abre el dialogo de eliminar `logs` (contenido filtrado) y captura; NO elige ningun boton (nada se borra).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Part = 'persist', [string]$Theme = 'dark', [string]$Helper = '/tmp/agm-qa124scene/iso/agm-helper', [string]$Root = "$env:TEMP\agm-qa124")
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
New-Item -ItemType Directory -Force $Out | Out-Null
$sock = 'qa124s'; $S = '/tmp/agm-qa124scene'
function Run($name, $proj, $script) {
  wsl.exe -d Ubuntu -- bash -c "tmux -L $sock kill-server 2>/dev/null; true" | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = $Helper; $env:AGM_TEST_STEP_MS = '1500'
  $env:AGM_TEST_SCRIPT = $script
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$S/$proj", '--socket', $sock, '--session', "$sock-0") -PassThru
  try {
    Start-Sleep -Milliseconds (1500 * ($script.Split(',').Count + 2) + 5000)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "124-qa-$name.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c "tmux -L $sock kill-server 2>/dev/null; true" | Out-Null
  }
}
if ($Part -eq 'persist') {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  Run "pa-guardar-$Theme" 'pa' "theme:$Theme,settings,projpatterns,stext:*.log,skey:enter"
  Get-Content "$Root\state\config.toml" | Set-Content (Join-Path $Out '124-qa-config-1.txt')
  Run "pa-reinicio-$Theme" 'pa' "theme:$Theme,expand:logs,expand:src"
  Run "b-$Theme" 'b' "theme:$Theme,expand:logs,expand:src"
}
if ($Part -eq 'delete') {
  New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  Run "eliminar-$Theme" 'pa' "theme:$Theme,expand:src,focustree,selclick:logs,seldelete"
}
