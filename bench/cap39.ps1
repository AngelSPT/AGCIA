<#
 cap39.ps1 - capturas de la story 39 con PrintWindow (sin entrada física, sin traer la ventana al frente):
   insignia del Panel a ancho normal y mínimo (FR-31) y orden del árbol (FR-33).
 Necesita agcia.exe con --features test-hooks y, en WSL, /tmp/dev39cap (proyectos qa/corto/orden y helper AISLADO agm-helper con HOME falso).
   .\cap39.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps
 Aborta si el escritorio está bloqueado. Estado/LOCALAPPDATA propios y socket tmux propio dev39c.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap39", [int]$StepMs = 1500, [string]$Wsl = '/mnt/c/Users/angel/dev/agm-dev39/bench/cap39.sh')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G39 { [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool r); }
'@
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/dev39cap'
$sc = @(
  @{ n = '01-panel-ancho-normal'; cwd = "$R/qa"; s = "open:$R/corto,panel"; feed = $true },
  @{ n = '02-panel-ancho-minimo'; cwd = "$R/qa"; s = "open:$R/corto,panel"; w = 372; h = 760; feed = $true },
  @{ n = '03-arbol-orden'; cwd = "$R/orden"; s = 'sizes' }
)
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($c in $sc) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L dev39c kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = "$R/agm-helper"
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $c.s
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $c.cwd, '--socket', 'dev39c', '--session', 'dev39c-0') -PassThru
  try {
    Start-Sleep -Seconds 4
    if ($c.feed) { (& wsl.exe -d Ubuntu -- bash $Wsl feed) | Out-Host }
    $n = ([regex]::Matches($c.s, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 2500)
    if ($c.w) { $p.Refresh(); [void][G39]::MoveWindow($p.MainWindowHandle, 100, 60, $c.w, $c.h, $true); Start-Sleep -Seconds 2 }
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$($c.n).png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L dev39c kill-server 2>/dev/null; true' | Out-Null
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
