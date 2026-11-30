<# dev97-opendbg.ps1 - Story 97 (FR-71): una apertura con -Delay ms de sondeo simulado (build hooks); lista los pings de UI > 16 ms y el log. Diagnostico de los parones de ~0,4 s al completarse una pestana. #>
param([int]$Delay = 2000)
. "$PSScriptRoot\common.ps1"
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class P97 {
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  public static double PingMs(IntPtr h) { var sw = System.Diagnostics.Stopwatch.StartNew(); IntPtr r; SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 0, 10000, out r); return sw.Elapsed.TotalMilliseconds; }
}
'@
$Root = "$env:TEMP\agm-d97-opendbg"; $SOCK = 'agm-d97-o'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
wsl.exe -d Ubuntu -- bash -c "mkdir -p /tmp/agm-d97-o/a" | Out-Null
[IO.File]::WriteAllText("$Root\state\state.json", "{`"version`":3,`"socket`":`"$SOCK`",`"tabs`":[],`"active`":0}", (New-Object Text.UTF8Encoding $false))
if ($Delay) { $env:AGM_TEST_PROBE_DELAY_MS = "$Delay" }
$env:AGM_TEST_SCRIPT = 'open:/tmp/agm-d97-o/a'; $env:AGM_TEST_STEP_MS = '2500'
$t0 = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$p = Start-Candidate "$env:TEMP\agm-d97-hooks\agcia.exe" @('--socket', $SOCK)
$t = Get-Date; while ($p.MainWindowHandle -eq [IntPtr]::Zero -and ((Get-Date) - $t).TotalSeconds -lt 20) { Start-Sleep -Milliseconds 100; $p.Refresh() }
$h = $p.MainWindowHandle
$sw = [Diagnostics.Stopwatch]::StartNew(); $slow = @()
while ($sw.Elapsed.TotalSeconds -lt 9) { $ms = [P97]::PingMs($h); if ($ms -gt 16) { $slow += ('{0} ms @ unix {1}' -f [math]::Round($ms), ([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())) }; Start-Sleep -Milliseconds 4 }
"arranque unix ms = $t0"; $slow
Get-Content "$Root\local\agm\logs\agm.log" | Select-Object -First 60   # marcas de tiempo = ms unix (restar el arranque impreso arriba)
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Remove-Item Env:AGM_TEST_PROBE_DELAY_MS, Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
wsl.exe -d Ubuntu -- bash -c "tmux -L $SOCK kill-server 2>/dev/null; rm -rf /tmp/agm-d97-o" | Out-Null
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
