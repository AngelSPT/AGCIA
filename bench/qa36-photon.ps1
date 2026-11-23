<#
 qa36-photon.ps1 - QA 36: indicador CERCANO A PANTALLA de la latencia de tecla (lo que la metrica `app` de --bench latency no ve: el Present y DWM).
 Metodo: entrada REAL (SendInput de la tecla X) a una instancia de agcia (bash sin tmux, estado de prueba) con la ventana en primer plano;
 t0 = QPC justo antes de SendInput; se sondea con BitBlt (CAPTUREBLT, region pequena de la ventana: lo que ha COMPUESTO DWM, no lo que
 pinto la app) hasta que cambia el hash de los pixeles; dt = QPC(cambio) - t0. Despues se envia BackSpace y se espera a que vuelva a la
 linea base. Incluye: cola de entrada de Windows + GPUI + pintado + Present + composicion DWM (resolucion ~1-2 ms por el sondeo).
 Es un indicador relativo (mismo sesgo en las dos variantes), no fotones reales.
 Seguridad: no inyecta nada si el usuario no lleva >= 8 s inactivo, si hay LogonUI o si la ventana de agcia no esta delante.
   .\qa36-photon.ps1 -Exe C:\...\agcia.exe -Variant new -N 100 -Out C:\...\res
 Salida: JSON con samples (ms) y p50/p95, y las incidencias (muestras omitidas por usuario activo / sin primer plano).
#>
param([string]$Exe, [string]$Variant = 'x', [int]$N = 100, [string]$Out = "$PSScriptRoot\results", [string]$Root = 'C:\Users\angel\dev\qa36-run\photon',
      [string]$Flwait = '', [int]$MinIdle = 8, [string]$Extra = '', [switch]$LibOnly, [switch]$Post, [int]$StableMs = 13, [int]$Lines = 60000)
. "$PSScriptRoot\focus.ps1"
if (-not ('PH36' -as [type])) {
Add-Type -TypeDefinition @'
using System; using System.Diagnostics; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class PH36 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk, sc; public uint fl, t; public IntPtr ex; public uint pad1, pad2; }
  [StructLayout(LayoutKind.Sequential)] public struct IN { public uint type; public KI ki; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc, ref BMI b, uint u, out IntPtr bits, IntPtr s, uint o);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, uint rop);
  [StructLayout(LayoutKind.Sequential)] public struct BMI { public int sz, w, h; public short pl, bc; public int comp, szi, xp, yp, cu, ci; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
  static void Key(ushort vk, ushort sc, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.vk = vk; i[0].ki.sc = sc; i[0].ki.fl = up ? 2u : 0u; SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  static IntPtr sdc, mdc, bits, hbm; static int W, H;
  static void Setup(int w, int h) {
    W = w; H = h; sdc = GetDC(IntPtr.Zero); mdc = CreateCompatibleDC(sdc);
    var b = new BMI(); b.sz = 40; b.w = w; b.h = -h; b.pl = 1; b.bc = 32;
    hbm = CreateDIBSection(mdc, ref b, 0, out bits, IntPtr.Zero, 0); SelectObject(mdc, hbm);
  }
  static ulong Grab(int x, int y) {
    BitBlt(mdc, 0, 0, W, H, sdc, x, y, 0x00CC0020 | 0x40000000);
    ulong hsh = 1469598103934665603UL; int n = W * H;
    for (int k = 0; k < n; k += 3) { int v = Marshal.ReadInt32(bits, k * 4); hsh = (hsh ^ (uint)v) * 1099511628211UL; }
    return hsh;
  }
  static void TypeStr(string t) { foreach (char c in t) { ushort vk = c == '\n' ? (ushort)0x0D : (ushort)char.ToUpper(c); Key(vk, 0, false); Key(vk, 0, true); } }
  // Story 36 seguimiento D1: tecla justo DESPUES de una rafaga. Cada muestra: Ctrl+L, `seq 1 <lines>` (rafaga), espera a que la region
  // este estable stableMs (fin de la rafaga), y entonces teclea X y mide hasta el cambio de pixeles. stableMs ~13 = apenas mas de 2 intervalos a 180 Hz.
  public static double[] RunPost(int x, int y, int w, int h, int n, int timeoutMs, int stableMs, int lines) {
    Setup(w, h); var res = new List<double>();
    for (int i = 0; i < n; i++) {
      Key(0x11, 0x1D, false); Key(0x4C, 0x26, false); Key(0x4C, 0x26, true); Key(0x11, 0x1D, true); System.Threading.Thread.Sleep(500);
      TypeStr("seq 1 " + lines + "\n");
      double t0 = Qpc(); ulong last = Grab(x, y); double lastChange = Qpc(); bool burst = false;
      while (Qpc() - t0 < 15000) { ulong g = Grab(x, y); if (g != last) { last = g; lastChange = Qpc(); burst = true; } else if (burst && Qpc() - lastChange >= stableMs) break; }
      ulong b0 = last; double ts = Qpc(); Key(0x58, 0x2D, false); Key(0x58, 0x2D, true);
      double dt = -1; while (Qpc() - ts < timeoutMs) { if (Grab(x, y) != b0) { dt = Qpc() - ts; break; } }
      res.Add(dt);
      System.Threading.Thread.Sleep(300); Key(0x08, 0x0E, false); Key(0x08, 0x0E, true); System.Threading.Thread.Sleep(300);
    }
    return res.ToArray();
  }
  public static double Qpc() { return Stopwatch.GetTimestamp() * 1000.0 / Stopwatch.Frequency; }
  // Devuelve ms de tecla->cambio visible por muestra (-1 = sin cambio en timeoutMs).
  public static double[] Run(int x, int y, int w, int h, int n, int timeoutMs, int seed) {
    Setup(w, h); var r = new Random(seed); var res = new List<double>();
    Key(0x11, 0x1D, false); Key(0x4C, 0x26, false); Key(0x4C, 0x26, true); Key(0x11, 0x1D, true); System.Threading.Thread.Sleep(700);   // Ctrl+L: la linea del cursor siempre arriba (avisos de starship la desplazaban)
    for (int i = 0; i < n; i++) {
      ulong b0 = Grab(x, y); System.Threading.Thread.Sleep(30); if (Grab(x, y) != b0) { System.Threading.Thread.Sleep(100); b0 = Grab(x, y); }
      double t0 = Qpc(); Key(0x58, 0x2D, false); Key(0x58, 0x2D, true);
      double dt = -1;
      while (Qpc() - t0 < timeoutMs) { if (Grab(x, y) != b0) { dt = Qpc() - t0; break; } }
      res.Add(dt);
      System.Threading.Thread.Sleep(60);
      Key(0x08, 0x0E, false); Key(0x08, 0x0E, true);
      double t1 = Qpc(); while (Qpc() - t1 < 400) { if (Grab(x, y) == b0) break; }
      double tw = Qpc(); double wait = 120 + r.NextDouble() * 20; while (Qpc() - tw < wait) { }   // fase aleatoria (fraccionaria) respecto al vblank
    }
    return res.ToArray();
  }
}
'@
}
[void][PH36]::SetProcessDPIAware()
if ($LibOnly) { return }
New-Item -ItemType Directory -Force $Out, "$Root\local", "$Root\state" | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
if ($Flwait) { $env:AGM_FLWAIT = $Flwait } else { Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue }
$args2 = @('--cmd','bash','--no-tmux','--socket','qa36p') + @($Extra -split ' ' | Where-Object { $_ })
$p = Start-Process -FilePath $Exe -ArgumentList $args2 -PassThru
try {
  Start-Sleep -Seconds 4
  $skipped = ''
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
  $h = [FG]::ByPid($p.Id)[0]
  $tries = 0; while ([FG]::GetForegroundWindow() -ne $h -and $tries -lt 30) { if ([PH36]::IdleSec() -ge $MinIdle) { foreach ($a in 1..3) { if ([FG]::Force($h, $a)) { break } } } ; Start-Sleep -Milliseconds 500; $tries++ }
  if ([FG]::GetForegroundWindow() -ne $h) { throw "la ventana de agcia no esta delante: $([FG]::Describe([FG]::GetForegroundWindow()))" }
  Add-Type -AssemblyName System.Windows.Forms
  $rc = New-Object System.Drawing.Rectangle; $wr = $null
  Add-Type -MemberDefinition '[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r); [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p); [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l,t,r,b; } [StructLayout(LayoutKind.Sequential)] public struct POINT { public int x,y; }' -Name W36 -Namespace Q -ErrorAction SilentlyContinue
  $r = New-Object Q.W36+RECT; [Q.W36]::GetClientRect($h, [ref]$r) | Out-Null
  $pt = New-Object Q.W36+POINT; [Q.W36]::ClientToScreen($h, [ref]$pt) | Out-Null
  # region: esquina superior izquierda del area de contenido; la ultima ventana con X en la primera fila del terminal. Se ajusta con -Extra no; fijo:
  $x = $pt.x + $env:QA36_RX; $y = $pt.y + $env:QA36_RY
  if (-not $env:QA36_RX) { $x = $pt.x + 10; $y = $pt.y + 126 }
  if ($Post) { $samples = [PH36]::RunPost($pt.x + 10, $pt.y + 900, 220, 80, $N, 250, $StableMs, $Lines) } else { $samples = [PH36]::Run($x, $y, 220, 30, $N, 250, 7) }
  if (@($samples | Where-Object { $_ -ge 0 }).Count -eq 0) {
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Out\agm-photon-$Variant-ALLMISSED.png" | Out-Null
    Copy-Item "$Root\local\agm\logs\agm.log" "$Out\agm-photon-$Variant-ALLMISSED.log" -ErrorAction SilentlyContinue
  }
  $ok = @($samples | Where-Object { $_ -ge 0 }); $miss = $samples.Count - $ok.Count
  $fgEnd = ([FG]::GetForegroundWindow() -eq $h)
  function Pct($v, $q) { $s = @($v | Sort-Object); if ($s.Count -eq 0) { return $null }; $k = ($s.Count - 1) * $q; $f = [math]::Floor($k); $c = [math]::Ceiling($k); [math]::Round($s[$f] + ($s[$c] - $s[$f]) * ($k - $f), 3) }
  $j = [ordered]@{ candidate='agm'; route='none'; scenario='photon-proxy'; variant=$Variant; unit='ms'; n=$ok.Count; missed=$miss; p50=(Pct $ok .5); p95=(Pct $ok .95); fg_at_end=$fgEnd; region="$x,$y"; samples=$ok }
  $f = "$Out\agm-none-photon-$Variant.json"; ($j | ConvertTo-Json -Compress) | Set-Content $f -Encoding UTF8
  "{0}: n={1} missed={2} p50={3} p95={4} fg_end={5}" -f $Variant, $ok.Count, $miss, $j.p50, $j.p95, $fgEnd
} finally { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }; Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue }
