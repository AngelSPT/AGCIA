<#
 dev104.ps1 - verificación de la story 104 (Ajustes) en Windows. Necesita agcia.exe con --features test-hooks.
   .\dev104.ps1 -Exe C:\x\agcia.exe -Mode flow|bench [-Root C:\x\run]
 - flow : abre Ajustes, cambia tema/comando/ajuste/no molestar, rechaza un socket inválido, cierra la ventana con
          CloseMainWindow (comprueba el vaciado al salir), muestra config.toml resultante y reabre para ver que persiste.
 - bench: R86 - 3 pestañas x 2 terminales (bash), mide el cambio de tema (themebench) y vuelca los ms del log.
 Estado/LOCALAPPDATA propios, socket tmux propio s104, helper desactivado. NO toca el config.toml real.
#>
param([Parameter(Mandatory)][string]$Exe, [ValidateSet('flow', 'bench')][string]$Mode = 'flow', [string]$Root = "$env:TEMP\agm-dev104run", [int]$StepMs = 1200)
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s104scene'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R/proj $R/p2 $R/p3" | Out-Null
function Start-App([string]$script, [string]$extraArgs = '') {
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s104 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $script
  Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 's104', '--session', 's104-0') -PassThru
}
function Wait-Steps([string]$script, [int]$extra = 4000) {
  $n = ([regex]::Matches($script, ',').Count + 2)
  Start-Sleep -Milliseconds ($StepMs * $n + $extra)
}
function Show-Log { Get-ChildItem "$Root\local" -Recurse -Filter agm.log | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern 'script:|ajustes|config.toml' } }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
try {
  if ($Mode -eq 'flow') {
    [IO.File]::WriteAllText("$Root\state\config.toml", "# mi config`r`nextra = 1`r`n")
    $s = 'settings,settingsstate,skey:right,skey:down,stext:bash,skey:enter,skey:down,skey:down,skey:space,skey:down,skey:space,skey:down,stext:mal socket,skey:enter,settingsstate,skey:escape,settingsstate,skey:end,settingsstate'
    $p = Start-App $s
    Wait-Steps $s
    [void]$p.CloseMainWindow(); [void]$p.WaitForExit(8000)
    if (-not $p.HasExited) { 'AVISO: la ventana no cerró sola'; Stop-Process -Id $p.Id -Force }
    '--- config.toml tras cerrar ---'; Get-Content "$Root\state\config.toml"
    '--- log ---'; Show-Log
    Remove-Item "$Root\local" -Recurse -Force; New-Item -ItemType Directory "$Root\local" | Out-Null
    $s2 = 'settingsstate,settings,settingsstate'
    $p = Start-App $s2
    Wait-Steps $s2
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    '--- reapertura ---'; Show-Log
  } else {
    $s = "open:$R/p2,open:$R/p3,activate:0,split:h:bash,activate:1,split:h:bash,activate:2,split:h:bash,themebench:light,themebench:vscode,themebench:dark,themebench:light,themebench:dark,themebench:vscode"
    $p = Start-App $s
    Wait-Steps $s 6000
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    Show-Log
  }
} finally {
  Get-Process agcia -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Stop-Process -Force
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s104 kill-server 2>/dev/null; rm -rf /tmp/s104scene; true' | Out-Null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
