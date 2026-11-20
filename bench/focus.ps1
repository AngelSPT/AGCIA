# Primer plano robusto para los harness que inyectan entrada real (compat.ps1, ime-test.ps1). Se carga con: . "$PSScriptRoot\focus.ps1"
# SetForegroundWindow a secas lo deniega Windows (foreground lock) cuando el script corre desde otra ventana en primer plano (p. ej. PowerShell 7 en
# Windows Terminal); el truco de Alt no basta. Aqui: la ventana se localiza por PID (EnumWindows) y se fuerza con AttachThreadInput al hilo en
# primer plano + BringWindowToTop/SetForegroundWindow/SwitchToThisWindow, con reintentos y verificacion. Si no se logra, se lanza una excepcion con
# diagnostico (ventana actual en primer plano) y el harness NO inyecta nada a ciegas.
if (-not ('FG' -as [type])) {
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class FG {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] static extern void SwitchToThisWindow(IntPtr h, bool alt);
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint a, uint b, IntPtr c, uint d);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
  public static string Describe(IntPtr h) {
    if (h == IntPtr.Zero) return "(ninguna)";
    uint pid; GetWindowThreadProcessId(h, out pid); var c = new StringBuilder(256); var t = new StringBuilder(256);
    GetClassName(h, c, 256); GetWindowText(h, t, 256);
    return "hwnd=0x" + h.ToInt64().ToString("X") + " pid=" + pid + " clase='" + c + "' titulo='" + t + "'";
  }
  // Ventanas visibles de nivel superior del PID, la de mayor area primero (la ventana principal de gpui, no auxiliares).
  public static IntPtr[] ByPid(uint want) {
    var l = new List<KeyValuePair<long, IntPtr>>();
    EnumWindows((h, _) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == want && IsWindowVisible(h) && GetWindow(h, 4 /*GW_OWNER*/) == IntPtr.Zero) {
        RECT r; GetWindowRect(h, out r); l.Add(new KeyValuePair<long, IntPtr>((long)(r.r - r.l) * (r.b - r.t), h));
      }
      return true;
    }, IntPtr.Zero);
    l.Sort((a, b) => b.Key.CompareTo(a.Key));
    var o = new IntPtr[l.Count]; for (int i = 0; i < o.Length; i++) o[i] = l[i].Value; return o;
  }
  static void Alt() { keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero); }
  // Un intento de forzar el primer plano. Devuelve true si la ventana lo tiene al terminar.
  public static bool Force(IntPtr h, int attempt) {
    if (GetForegroundWindow() == h) return true;
    if (IsIconic(h)) ShowWindow(h, 9 /*SW_RESTORE*/);
    SystemParametersInfo(0x2001 /*SETFOREGROUNDLOCKTIMEOUT*/, 0, IntPtr.Zero, 0);   // sin SPIF_UPDATEINIFILE: solo esta sesion
    uint pid, me = GetCurrentThreadId();
    IntPtr fg = GetForegroundWindow(); uint fgT = fg == IntPtr.Zero ? 0 : GetWindowThreadProcessId(fg, out pid);
    uint tgT = GetWindowThreadProcessId(h, out pid);
    bool a1 = fgT != 0 && fgT != me && AttachThreadInput(me, fgT, true);
    bool a2 = tgT != 0 && tgT != me && tgT != fgT && AttachThreadInput(me, tgT, true);
    try {
      Alt();
      if (attempt >= 2) { ShowWindow(h, 6 /*MINIMIZE*/); ShowWindow(h, 9); }   // ultimo recurso: minimizar y restaurar
      BringWindowToTop(h); SetForegroundWindow(h); SwitchToThisWindow(h, true);
    } finally {
      if (a2) AttachThreadInput(me, tgT, false);
      if (a1) AttachThreadInput(me, fgT, false);
    }
    return GetForegroundWindow() == h;
  }
}
'@
}

# Espera la ventana principal del proceso (por PID, visible, que responda) y la pone en primer plano. Devuelve el hwnd.
# Lanza excepcion con diagnostico si no hay ventana o no se logra el primer plano tras los reintentos.
function Get-AppWindow($Proc, [int]$TimeoutMs = 15000) {
  $t0 = Get-Date
  while (((Get-Date) - $t0).TotalMilliseconds -lt $TimeoutMs) {
    $ws = @([FG]::ByPid([uint32]$Proc.Id))
    if ($ws.Count -gt 0) { return $ws[0] }
    Start-Sleep -Milliseconds 250
  }
  throw "sin ventana visible del PID $($Proc.Id)"
}
function Set-AppForeground([IntPtr]$H, [int]$Tries = 6) {
  for ($i = 0; $i -lt $Tries; $i++) {
    if ([FG]::Force($H, [math]::Min($i, 2))) { Start-Sleep -Milliseconds 400; if ([FG]::GetForegroundWindow() -eq $H) { return } }
    Start-Sleep -Milliseconds 500
  }
  throw "la ventana no esta en primer plano tras $Tries intentos (no se inyecta nada). App: $([FG]::Describe($H)); en primer plano: $([FG]::Describe([FG]::GetForegroundWindow()))"
}
