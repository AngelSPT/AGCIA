<#
 qa109.ps1 - QA story 109 (manual renderizado) en Windows. Necesita agcia.exe (debug, --features test-hooks).
   .\qa109.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps -Case reload|flow|keys|shots|narrow
 Estado/LOCALAPPDATA propios (temporales), socket tmux propio qa109, helper desactivado. Sin portapapeles. NO toca config/log reales.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Out = "$env:TEMP\agm-qa109-out", [ValidateSet('reload', 'flow', 'flow2', 'keys', 'shots', 'narrow')][string]$Case = 'flow', [string]$Root = "$env:TEMP\agm-qa109-run", [int]$StepMs = 1200, [string[]]$Themes = @('dark', 'light', 'vscode'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W109 { [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); }
'@
$R = '/tmp/qa109scene'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R/proj/src; echo 'fn main(){}' > $R/proj/src/main.rs; echo hola > $R/proj/a.txt" | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
function Run([string]$script, [string]$theme = 'dark', [string]$shot = '', [int]$narrow = 0) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  [IO.File]::WriteAllText("$Root\state\config.toml", "theme = `"$theme`"`r`n")
  wsl.exe -d Ubuntu -- bash -c 'tmux -L qa109 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $script
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 'qa109', '--session', 'qa109-0') -PassThru
  try {
    if ($narrow -gt 0) { Start-Sleep 3; $p.Refresh(); [void][W109]::SetWindowPos($p.MainWindowHandle, [IntPtr]::Zero, 50, 50, $narrow, 700, 0x4) }
    $n = ([regex]::Matches($script, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 4000)
    if ($shot) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $shot }
    $alive = -not $p.HasExited
    "VIVO=$alive"
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L qa109 kill-server 2>/dev/null; true' | Out-Null
  }
  Get-ChildItem "$Root\local" -Recurse -Filter agm.log | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern 'script:|panic|hover style|ERROR' | ForEach-Object { $_.Line } }
}
try {
  if ($Case -eq 'reload') {
    Run 'tree,cpalette:recargar el arbol,palettepick,key:f5,key:f5,cpalette:recargar el arbol,palettepick,tabstate' 'dark' "$Out\109qa-recargar.png"
  }
  if ($Case -eq 'flow') {
    Run 'manual,manualestado,manualbuscar:configuracion,manualestado,manualsig,manualestado,manualant,manualestado,manualindice:3,manualestado,manualindice:12,manualestado,theme:light,manualestado,theme:vscode,manualestado,manualbuscar:zzzzqq,manualestado,manualbuscar:,manualestado,key:escape,manualstate'
  }
  if ($Case -eq 'flow2') {
    Run 'manual,manualbuscar:PESTANAS,manualestado,manualsig,manualestado,manualsig,manualestado,manualant,manualestado,manualant,manualestado,key:escape,manualstate,tabstate'
  }
  if ($Case -eq 'keys') {
    Run 'manual,manualestado,key:tab,manualestado,key:tab,manualestado,key:down,key:down,key:down,manualestado,key:enter,manualestado,key:tab,manualestado,key:shift-tab,manualestado,key:shift-tab,manualestado,key:tab,key:tab,manualestado,key:escape,manualstate' 'dark' "$Out\109qa-teclas.png"
  }
  if ($Case -eq 'shots') {
    foreach ($t in $Themes) { Run 'manual,manualbuscar:configuracion,manualindice:4,key:tab,key:tab,key:down' $t "$Out\109qa-foco-$t.png" }
  }
  if ($Case -eq 'narrow') {
    foreach ($t in $Themes) { Run 'manual,manualbuscar:terminal,manualsig' $t "$Out\109qa-estrecha-$t.png" 640 }
  }
} finally { Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue }
