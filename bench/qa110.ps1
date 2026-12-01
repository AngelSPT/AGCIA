<#
 qa110.ps1 - QA de la story 110 (helper autoinstalable). Ventana propia, sin inyectar teclado (solo pasos de guion AGM_TEST_SCRIPT),
 estado/LOCALAPPDATA propios, socket tmux propio, --cmd bash. NUNCA toca ~/.local/bin/agm-helper ni ~/.claude/settings.json reales:
 AGM_TEST_HELPER_DEST y AGM_TEST_HELPER_HOME apuntan a /tmp/agm-qa110-win. Requiere agcia.exe con --features test-hooks.
   .\qa110.ps1 -Exe C:\..\agcia.exe -Out C:\..\caps -Part missing|outdated|hooks [-Theme dark|light|vscode]
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [ValidateSet('missing','outdated','hooks')][string]$Part = 'missing', [string]$Theme = 'dark', [string]$Root = "$env:TEMP\agm-qa110")
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\focus.ps1"
New-Item -ItemType Directory -Force $Out | Out-Null
$sock = 'qa110s'
$log = "$Root\local\agm\logs\agm.log"
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
function Shot($name) { & "$PSScriptRoot\shot.ps1" -ProcessId $script:p.Id -Out (Join-Path $Out "110-banda-$name.png") | Out-Null }
$fails = 0
function Ok($m) { Write-Host "ok:   $m" }
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }

Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
Wsl "tmux -L $sock kill-server 2>/dev/null; rm -rf /tmp/agm-qa110-win; mkdir -p /tmp/agm-qa110-win/proj /tmp/agm-qa110-win/home/.claude /tmp/agm-qa110-win/bin" | Out-Null
$dest = '/tmp/agm-qa110-win/bin/agm-helper'
switch ($Part) {
  'missing'  { $dest = '/tmp/agm-qa110-win/nuevo/dir/agm-helper' }
  'outdated' { Wsl "printf '#!/bin/sh\necho agm-helper 0.0.9 \(proto 1\)\n' > $dest; chmod 755 $dest" | Out-Null }
  'hooks'    { Wsl "echo '{\`"model\`":\`"x\`"}' > /tmp/agm-qa110-win/home/.claude/settings.json" | Out-Null }
}
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
$env:AGM_TEST_HELPER_DEST = $dest; $env:AGM_TEST_HELPER_HOME = '/tmp/agm-qa110-win/home'
$script = switch ($Part) {
  'missing'  { "theme:$Theme,helperstate,helper_install,helperstate" }
  'outdated' { "theme:$Theme,helperstate,helper_install,helperstate" }
  'hooks'    { "theme:$Theme,helper_install,helperstate,helper_hooks,helperstate,helper_hooks,helperstate" }
}
$env:AGM_TEST_STEP_MS = '5000'; $env:AGM_TEST_SCRIPT = $script
$script:p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', '/tmp/agm-qa110-win/proj', '--socket', $sock, '--session', "$sock-0") -PassThru
try {
  $hw = Get-AppWindow $script:p
  Start-Sleep -Seconds 6
  Shot "$Part-$Theme-1-antes"
  Start-Sleep -Seconds 5
  Shot "$Part-$Theme-2-instalando"
  Start-Sleep -Seconds (5 * $script.Split(',').Count)
  Shot "$Part-$Theme-3-despues"
  Write-Host "== destino =="
  Write-Host (Wsl "ls -la $dest; $dest --version; ls -A /tmp/agm-qa110-win/nuevo/dir /tmp/agm-qa110-win/bin 2>&1; ls -la /tmp/agm-qa110-win/home/.claude; cat /tmp/agm-qa110-win/home/.claude/settings.json | head -c 600")
  Write-Host "FALLOS: $fails"
} finally {
  Stop-Process -Id $script:p.Id -Force -ErrorAction SilentlyContinue
  Copy-Item $log "$Out\agm110-$Part-$Theme.log" -ErrorAction SilentlyContinue
  Wsl "tmux -L $sock kill-server 2>/dev/null; true" | Out-Null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
