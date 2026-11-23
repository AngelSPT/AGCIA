<#
 gate23.ps1 - e2e de la story 23 (confirmación al cerrar pestaña, Ctrl+Shift+K = cerrar sin terminar, estado del MVP).
 Necesita un agcia.exe compilado con --features test-hooks (con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y sockets propios (qa29xt/qa29xm): no toca estado ni sockets reales.
   .\gate23.ps1 -What dialog  -Exe C:\x\agcia.exe   # diálogo: Esc, cierre sin preguntar en el shell, detach, casilla persistida
   .\gate23.ps1 -What restore -Exe C:\x\agcia.exe   # state.json del MVP (bench\mvp-state.json con bash) se restaura idéntico
 Los pasos usan AGM_TEST_SCRIPT (closereq = flujo del × / Ctrl+Shift+W; detach = Ctrl+Shift+K; confirm:<tecla> = tecla al diálogo).
#>
param([Parameter(Mandatory)][ValidateSet('dialog','restore','detach')][string]$What, [Parameter(Mandatory)][string]$Exe,
  [string]$Root = 'C:\Users\angel\dev\qa29x-gate', [int]$StepMs = 1800)
$ErrorActionPreference = 'Continue'
$fail = 0
function Check($name, $ok, $detail = '') { if ($ok) { "PASS  $name" } else { "FAIL  $name  $detail"; $script:fail++ } }
function Tmux($sock, $args2) { (& wsl.exe -d Ubuntu -- tmux -L $sock @args2 2>$null) -join "`n" }
function Run-App($script, $extraWaitMs = 4000) {
  $env:AGM_TEST_SCRIPT = $script; $env:AGM_TEST_STEP_MS = "$StepMs"
  $n = ($script -split ',').Count + 1
  $p = Start-Process -FilePath $Exe -PassThru
  try { Start-Sleep -Milliseconds ($StepMs * $n + $extraWaitMs) } finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  Start-Sleep -Seconds 1
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
$log = "$Root\local\agm\logs\agm.log"
switch ($What) {
  'dialog' {
    $sock = 'qa29xt'
    wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa29xb /tmp/qa29xc /tmp/qa29xd /tmp/qa29xe' | Out-Null
    Tmux $sock @('kill-server') | Out-Null
    Set-Content "$Root\state\config.toml" "cmd = `"bash`"`ncwd = `"/tmp/qa29xb`"`nsocket = `"$sock`"`n" -Encoding ASCII
    $steps = 'split:h:bash,type:sleep 300\r,closereq:0,confirm:escape,open:/tmp/qa29xc,closereq:1,open:/tmp/qa29xd,sizes,sizes,detach:1,closereq:0,confirm:tab,confirm:space,confirm:tab,confirm:enter'
    Run-App $steps 5000
    $lg = Get-Content $log -Raw
    Check 'sleep en primer plano abre el diálogo' ($lg -match 'cerrar pestaña qa29xb-0: confirmación \(en primer plano: \["sleep"\]')
    Check 'Esc cancela (la pestaña sigue)' ($lg -match 'cerrar pestaña: cancelado')
    Check 'pestaña con solo shells cierra sin preguntar' ($lg -match 'cerrar pestaña qa29xc-0: todos los paneles en el shell; sin confirmación')
    Check 'Ctrl+Shift+K: cierra sin terminar sesiones' ($lg -match 'pestaña cerrada sin terminar sesiones: sesion=qa29xd-0')
    $ls = Tmux $sock @('list-sessions')
    Check 'tras K la sesión qa29xd-0 sigue viva' ($ls -match 'qa29xd-0:') $ls
    Check 'tras confirmar se terminaron las de qa29xb' ($ls -notmatch 'qa29xb-\d') $ls
    Check 'qa29xc-0 (cerrada en el shell) terminada' ($ls -notmatch 'qa29xc-0:') $ls
    $st = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json
    Check 'casilla «No volver a preguntar» persistida' ($st.skip_close_confirm -eq $true)
    # 2.ª ejecución con la preferencia guardada: cierra sin diálogo aunque haya sleep en primer plano
    Remove-Item $log -ErrorAction SilentlyContinue
    Run-App 'open:/tmp/qa29xe,type:sleep 300\r,closereq:0' 3000
    $lg = Get-Content $log -Raw
    Check 'con la preferencia guardada no hay diálogo' (($lg -notmatch 'confirmación') -and ($lg -match 'pestaña cerrada: sesion=qa29xe-0'))
    $ls = Tmux $sock @('list-sessions')
    Check 'y la sesión se terminó' ($ls -notmatch 'qa29xe-0:') $ls
    Tmux $sock @('kill-server') | Out-Null
  }
  'detach' {
    # D3 (S43): Ctrl+Shift+K guarda el layout completo y reabrir la carpeta lo restaura con las sesiones reenganchadas.
    $sock = 'qa29xt'
    wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa29xb /tmp/qa29xc' | Out-Null
    Tmux $sock @('kill-server') | Out-Null
    Set-Content "$Root\state\config.toml" "cmd = `"bash`"`ncwd = `"/tmp/qa29xb`"`nsocket = `"$sock`"`n" -Encoding ASCII
    Run-App 'split:h:bash,type:sleep 777\r,sizes,detach:0,open:/tmp/qa29xc,open:/tmp/qa29xb,sizes' 5000
    $lg = Get-Content $log -Raw
    $before = Tmux $sock @('list-sessions')
    Check 'K desacopla guardando el layout' ($lg -match 'pestaña cerrada sin terminar sesiones: sesion=qa29xb-0 paneles=2')
    Check 'al reabrir la carpeta se restaura el layout' ($lg -match 'pestaña desacoplada de /tmp/qa29xb: se restaura con sesiones')
    Check 'la carpeta otra no adopta paneles ajenos' ($lg -notmatch 'desacoplada de /tmp/qa29xc')
    Check 'la pestaña restaurada tiene 2 paneles' (([regex]::Matches($lg, 'panel \d: sesion=qa29xb-\d')).Count -ge 4)
    Check 'sin sesiones nuevas ni huérfanas (3: qa29xb-0, qa29xb-1, qa29xc-0)' ((($before -split "`n") | Where-Object { $_ }).Count -eq 3) $before
    $st = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json
    Check 'la pestaña desacoplada salió de la lista (restaurada)' (-not $st.detached)
    Tmux $sock @('kill-server') | Out-Null
  }
  'restore' {
    $sock = 'qa29xm'
    wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa29xm/a /tmp/qa29xm/b /tmp/qa29xm/c' | Out-Null
    Tmux $sock @('kill-server') | Out-Null
    $raw = (Get-Content "$PSScriptRoot\mvp-state.json" -Raw).Replace('@SOCK@', $sock).Replace('"cmd": "claude"', '"cmd": "bash"').Replace('@WSLC@', '/tmp/qa29xm/c').Replace('@WINC_JSON@', '/tmp/qa29xm/c')
    Set-Content "$Root\state\state.json" $raw -Encoding ASCII
    $orig = $raw | ConvertFrom-Json
    Run-App 'sizes' 6000
    $now = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json
    $a = $orig | ConvertTo-Json -Depth 20 -Compress; $b = $now | ConvertTo-Json -Depth 20 -Compress
    Check 'state.json del MVP idéntico tras abrir y cerrar la app' ($a -eq $b) "`n$a`n$b"
    Check 'sin el campo nuevo en el fichero' ((Get-Content "$Root\state\state.json" -Raw) -notmatch 'skip_close_confirm')
    $lg = Get-Content $log -Raw
    Check 'la app restauró 3 pestañas' ($lg -match 'pestañas=3')
    $ls = Tmux $sock @('list-sessions')
    $cnt = ($ls -split "`n" | Where-Object { $_ }).Count
    Check 'paneles restaurados con su sesión (10)' ($cnt -eq 10) "sesiones=$cnt"
    Tmux $sock @('kill-server') | Out-Null
  }
}
"FALLOS: $fail"
exit $fail
