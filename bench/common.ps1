# Funciones comunes de los scripts de medición del spike. Se carga con: . "$PSScriptRoot\common.ps1"
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class W32 {
  [StructLayout(LayoutKind.Sequential)] public struct PMC2 { public uint cb; public uint PageFaultCount; public UIntPtr PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage, QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage, PrivateUsage, PrivateWorkingSetSize; public ulong SharedCommitUsage; }
  [DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint a, bool i, uint pid);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  [DllImport("psapi.dll")] public static extern bool GetProcessMemoryInfo(IntPtr h, ref PMC2 c, uint cb);
  [DllImport("kernel32.dll")] public static extern bool GetProcessTimes(IntPtr h, out long c, out long e, out long k, out long u);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  // Devuelve "hwnd|pid|clase|titulo" de todas las ventanas visibles de nivel superior
  public static List<string> Windows() {
    var l = new List<string>();
    EnumWindows((h, _) => { if (IsWindowVisible(h)) { uint pid; GetWindowThreadProcessId(h, out pid); var c = new StringBuilder(256); GetClassName(h, c, 256); var t = new StringBuilder(256); GetWindowText(h, t, 256); l.Add(h.ToInt64() + "|" + pid + "|" + c + "|" + t); } return true; }, IntPtr.Zero);
    return l;
  }
  public static bool Responds(IntPtr h, uint ms) { IntPtr r; return SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 2 /*ABORTIFHUNG*/, ms, out r) != IntPtr.Zero; }
  public static bool Mem(uint pid, out ulong ws, out ulong pws) {
    ws = 0; pws = 0; var h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return false;
    var c = new PMC2(); c.cb = (uint)Marshal.SizeOf(typeof(PMC2)); bool ok = GetProcessMemoryInfo(h, ref c, c.cb);
    if (ok) { ws = (ulong)c.WorkingSetSize; pws = (ulong)c.PrivateWorkingSetSize; } CloseHandle(h); return ok;
  }
  public static double CpuSeconds(uint pid) {
    var h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return -1; long c, e, k, u; bool ok = GetProcessTimes(h, out c, out e, out k, out u); CloseHandle(h);
    return ok ? (k + u) / 1e7 : -1;
  }
}
'@

function Get-Pct([double[]]$a, [double]$p) {
  if (-not $a -or $a.Count -eq 0) { return $null }
  $s = $a | Sort-Object; $r = $p / 100 * ($s.Count - 1); $lo = [math]::Floor($r); $hi = [math]::Ceiling($r)
  return [double]($s[$lo] + ($s[$hi] - $s[$lo]) * ($r - $lo))   # interpolación lineal (como numpy)
}

function Write-Result($Dir, $Name, $Candidate, $Route, $Scenario, $Unit, [double[]]$Samples, $Notes, $Extra) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $o = [ordered]@{ candidate = $Candidate; route = $Route; scenario = $Scenario; unit = $Unit; samples = @($Samples)
    p50 = (Get-Pct $Samples 50); p95 = (Get-Pct $Samples 95); notes = $Notes }
  if ($Extra) { foreach ($k in $Extra.Keys) { $o[$k] = $Extra[$k] } }
  $path = Join-Path $Dir $Name
  ($o | ConvertTo-Json -Depth 8) | Set-Content -Encoding UTF8 $path
  Write-Host "-> $path  p50=$($o.p50) p95=$($o.p95) $Unit"
}

# Snapshot de procesos (una sola consulta CIM): pid -> {ppid,name,cmd,created}
function Get-ProcTable {
  $t = @{}
  foreach ($p in Get-CimInstance Win32_Process) { $t[[int]$p.ProcessId] = $p }
  return $t
}

# Árbol del candidato: raíces + descendientes por PPID (recursivo) + procesos msedgewebview2 que no cuelgan por PPID
# (localizados por --webview-exe-pid=<pid de la app> o --webview-exe-name=<exe>, y sus descendientes).
function Get-Tree([int[]]$RootPids, [string[]]$ExeNames = @()) {
  $tab = Get-ProcTable; $set = New-Object 'System.Collections.Generic.HashSet[int]'
  $kids = @{}; foreach ($p in $tab.Values) { $pp = [int]$p.ParentProcessId; if (-not $kids.ContainsKey($pp)) { $kids[$pp] = @() }; $kids[$pp] += [int]$p.ProcessId }
  $q = New-Object System.Collections.Queue
  function Add-One($id) { if ($tab.ContainsKey($id) -and $set.Add($id)) { $q.Enqueue($id) } }
  foreach ($r in $RootPids) { Add-One $r }
  # WebView2 huérfanos por argumento
  foreach ($p in $tab.Values) {
    if ($p.Name -ne 'msedgewebview2.exe' -or -not $p.CommandLine) { continue }
    $cl = $p.CommandLine; $hit = $false
    foreach ($r in $RootPids) { if ($cl -match "--webview-exe-pid=$r(\s|$)") { $hit = $true } }
    foreach ($n in $ExeNames) { if ($n -and $cl -match [regex]::Escape("--webview-exe-name=$n")) { $hit = $true } }
    if ($hit) { Add-One ([int]$p.ProcessId) }
  }
  # un hijo solo cuenta si se creó después que su padre (un PID reutilizado tiene PPID de un padre ya muerto)
  function Born-After($child, $parent) { try { return ([datetime]$child.CreationDate) -ge ([datetime]$parent.CreationDate) } catch { return $true } }
  while ($q.Count) { $id = $q.Dequeue(); if ($kids.ContainsKey($id)) { foreach ($c in $kids[$id]) { if (Born-After $tab[$c] $tab[$id]) { Add-One $c } } } }
  # el árbol de msedgewebview2 puede colgar de un padre muerto: añade los que comparten --user-data-dir con alguno ya incluido
  $udd = @{}; foreach ($id in $set) { $c = $tab[$id].CommandLine; if ($tab[$id].Name -eq 'msedgewebview2.exe' -and $c -match '--user-data-dir=("[^"]+"|\S+)') { $udd[$Matches[1]] = 1 } }
  if ($udd.Count) { foreach ($p in $tab.Values) { if ($p.Name -eq 'msedgewebview2.exe' -and $p.CommandLine -match '--user-data-dir=("[^"]+"|\S+)' -and $udd.ContainsKey($Matches[1])) { Add-One ([int]$p.ProcessId) } } }
  while ($q.Count) { $id = $q.Dequeue(); if ($kids.ContainsKey($id)) { foreach ($c in $kids[$id]) { if (Born-After $tab[$c] $tab[$id]) { Add-One $c } } } }
  return @($set | ForEach-Object { $tab[$_] })
}

function Get-Mem($Procs) {
  $rows = @(); $ws = 0.0; $pws = 0.0
  foreach ($p in $Procs) {
    [uint64]$w = 0; [uint64]$pw = 0
    if ([W32]::Mem([uint32]$p.ProcessId, [ref]$w, [ref]$pw)) { $ws += $w; $pws += $pw; $rows += [pscustomobject]@{ pid = [int]$p.ProcessId; name = $p.Name; ws_mb = [math]::Round($w / 1MB, 1); pws_mb = [math]::Round($pw / 1MB, 1) } }
  }
  return [pscustomobject]@{ ws_mb = $ws / 1MB; pws_mb = $pws / 1MB; rows = $rows }
}

function Get-Vmmem {
  $r = [ordered]@{}
  foreach ($n in 'vmmem', 'vmmemWSL', 'VmmemWSL') { foreach ($p in (Get-Process -Name $n -ErrorAction SilentlyContinue)) { $r["$($p.ProcessName)#$($p.Id)"] = [math]::Round($p.WorkingSet64 / 1MB, 1) } }
  return $r
}

# Lanza el candidato. Devuelve el objeto Process (puede ser un lanzador que sale enseguida, como wt.exe).
function Start-Candidate($Exe, $ArgList) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $Exe; $psi.UseShellExecute = $false
  if ($ArgList) { $psi.Arguments = (($ArgList | ForEach-Object { if ($_ -eq '' -or $_ -match '[\s"]') { '"' + ($_ -replace '"','\"') + '"' } else { $_ } }) -join ' ') }   # PS 5.1 no tiene ArgumentList
  return [System.Diagnostics.Process]::Start($psi)
}

function Stop-Tree($Procs) {
  foreach ($p in ($Procs | Sort-Object { [int]$_.ProcessId } -Descending)) { Stop-Process -Id ([int]$p.ProcessId) -Force -ErrorAction SilentlyContinue }
}

# Resuelve las raíces: -RootPid | -Name (proceso más reciente con ese nombre) | proceso lanzado
function Resolve-Roots($Proc, $RootPid, $Name) {
  if ($RootPid) { return @([int]$RootPid) }
  if ($Name) { $p = Get-Process -Name $Name -ErrorAction SilentlyContinue | Sort-Object StartTime | Select-Object -Last 1; if (-not $p) { throw "no hay proceso $Name" }; return @($p.Id) }
  return @($Proc.Id)
}

# Story 36: aislamiento del estado. Ningun script de bench debe leer/escribir %LOCALAPPDATA%\agm real (estado, logs, sockets).
# Si el llamador ya fijo un LOCALAPPDATA distinto del real (p. ej. gate22: -Root), se respeta; si no, se usa una carpeta de prueba.
function Use-TestState([string]$Root = '') {
  $real = Join-Path $env:USERPROFILE 'AppData\Local'
  if (-not $Root) { $Root = if ($env:AGM_BENCH_STATE) { $env:AGM_BENCH_STATE } else { Join-Path $env:TEMP 'agm-bench-state' } }
  if (-not $env:LOCALAPPDATA -or $env:LOCALAPPDATA -ieq $real) { $env:LOCALAPPDATA = Join-Path $Root 'local' }
  if (-not $env:AGM_STATE_DIR) { $env:AGM_STATE_DIR = Join-Path $Root 'state' }
  New-Item -ItemType Directory -Force $env:LOCALAPPDATA, $env:AGM_STATE_DIR | Out-Null
  if ($env:LOCALAPPDATA -ieq $real) { throw 'LOCALAPPDATA sigue siendo el real: se aborta' }
}
