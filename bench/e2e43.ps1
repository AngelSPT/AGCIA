<#
 e2e43.ps1 - e2e de la story 43 (folders.json: favoritos y recientes, núcleo sin UI) con el build `--features test-hooks`.
 Siempre con AGM_STATE_DIR/LOCALAPPDATA de prueba (-Root) y socket tmux propio dev43e: no toca estado ni sockets reales.
   .\e2e43.ps1 -Exe C:\...\agcia.exe [-Root C:\Users\angel\dev\dev43-e2e]
 Escenarios (cada uno arranca la app, ejecuta AGM_TEST_SCRIPT y la cierra):
   A  abrir A, B, enfocar A, abrir carpeta WSL, abrir inexistente => recientes [wsl, A, B]; A no duplicada; la inexistente no entra
   B  reinicio sin script => folders.json intacto (persiste)
   C  folders.json corrupto => la app arranca, queda folders.json.bad y se crea uno válido tras abrir
   D  folders.json de versión 9 => la app arranca y el fichero queda byte a byte igual tras abrir
 Imprime un resumen PASS/FAIL por comprobación; limpia el estado, el servidor tmux y las carpetas al terminar.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\dev43-e2e', [int]$StepMs = 1500)
$ErrorActionPreference = 'Stop'
$sock = 'dev43e'
$fail = 0
function Check($name, $ok, $detail = '') { if ($ok) { "PASS  $name" } else { "FAIL  $name  $detail"; $script:fail++ } }
function Wsl { wsl.exe -d Ubuntu -- @args }
function Reset-Dirs {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory "$Root\state", "$Root\local", "$Root\A", "$Root\B" -Force | Out-Null
  Set-Content "$Root\state\config.toml" "cmd = `"bash`"`nsocket = `"$sock`"" -Encoding ASCII
  Wsl bash -c 'mkdir -p /tmp/dev43e/w' | Out-Null
}
function Run-App($script, $seconds) {
  $env:AGM_STATE_DIR = "$Root\state"; $env:LOCALAPPDATA = "$Root\local"; $env:AGM_TEST_STEP_MS = "$StepMs"
  if ($script) { $env:AGM_TEST_SCRIPT = $script } else { Remove-Item env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
  $p = Start-Process -FilePath $Exe -PassThru
  Start-Sleep -Seconds $seconds
  $alive = -not $p.HasExited
  if ($alive) { Stop-Process -Id $p.Id -Force }
  Start-Sleep -Milliseconds 600
  Remove-Item env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
  return $alive
}
function Book { Get-Content "$Root\state\folders.json" -Raw | ConvertFrom-Json }
try {
  Reset-Dirs
  $a = "$Root\A"; $b = "$Root\B"; $w = '/tmp/dev43e/w'
  $steps = "open:$a,open:$b,openfocus:$($a.ToLower()),openfocus:$w,open:$Root\NoExiste"
  $alive = Run-App $steps (2 + 5 * ($StepMs / 1000) + 3)
  Check 'A: la app seguía viva' $alive
  Check 'A: folders.json existe' (Test-Path "$Root\state\folders.json")
  $bk = Book
  $paths = @($bk.recents | ForEach-Object { $_.path })
  "recientes: " + ($paths -join ' | ')
  Check 'A: 3 recientes (la inexistente no entra)' ($paths.Count -eq 3) "n=$($paths.Count)"
  Check 'A: orden wsl, A, B' ($paths.Count -ge 3 -and $paths[0] -eq $w -and $paths[1].ToLower() -eq $a.ToLower() -and $paths[2].ToLower() -eq $b.ToLower())
  $st = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json
  $nA = @($st.tabs | Where-Object { $_.origin.ToLower() -eq $a.ToLower() }).Count
  Check 'A: A no duplicada como pestaña (open_or_focus)' ($nA -eq 1) "pestañas A=$nA"
  Check 'A: sin .tmp residual' (-not (Test-Path "$Root\state\folders.json.tmp"))
  $before = Get-Content "$Root\state\folders.json" -Raw
  Wsl tmux -L $sock kill-server 2>$null | Out-Null
  $alive = Run-App '' 6
  Check 'B: reinicio sin script, app viva' $alive
  Check 'B: folders.json persiste intacto al reiniciar (restaurar no cuenta)' ((Get-Content "$Root\state\folders.json" -Raw) -eq $before)
  Wsl tmux -L $sock kill-server 2>$null | Out-Null

  Reset-Dirs
  Set-Content "$Root\state\folders.json" '{"version":1,"recents":[{"path":"C:\x"' -Encoding ASCII
  $alive = Run-App "open:$Root\A" 8
  Check 'C: arranca con folders.json corrupto' $alive
  Check 'C: copia .bad' (Test-Path "$Root\state\folders.json.bad")
  $bk = Book
  Check 'C: nuevo folders.json válido con 1 reciente' (@($bk.recents).Count -eq 1)
  Wsl tmux -L $sock kill-server 2>$null | Out-Null

  Reset-Dirs
  $newer = '{"version":9,"recents":[{"path":"C:\\x","at_ms":1}],"futuro":true}'
  [IO.File]::WriteAllText("$Root\state\folders.json", $newer)
  $alive = Run-App "open:$Root\A" 8
  Check 'D: arranca con folders.json de versión mayor' $alive
  Check 'D: el fichero de versión mayor queda byte a byte igual' ([IO.File]::ReadAllText("$Root\state\folders.json") -eq $newer)
  Check 'D: sin .bad' (-not (Test-Path "$Root\state\folders.json.bad"))
} finally {
  Wsl tmux -L $sock kill-server 2>$null | Out-Null
  Wsl bash -c 'rm -rf /tmp/dev43e' | Out-Null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
if ($fail) { "FALLOS: $fail"; exit 1 } else { 'TODO OK' }
