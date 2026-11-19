# Prueba de entrada de texto (teclas muertas / WM_CHAR) de spike-gpui con teclado espanol, inyectada con SendInput.
# uso: powershell -File ime-test.ps1 -Route a|b [-Tmux]
# Carga temporalmente la distribucion 0000040A en la ventana lanzada (solo en ella) y restaura la original.
param([string]$Route = 'a', [switch]$Tmux, [string]$Shot = '')
$ErrorActionPreference = 'Continue'
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class K {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr LoadKeyboardLayout(string k, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  static void Send(ushort vk, ushort sc, uint fl) {
    var i = new IN[1]; i[0].type = 1; i[0].ki.vk = vk; i[0].ki.sc = sc; i[0].ki.fl = fl;
    SendInput(1, i, Marshal.SizeOf(typeof(IN)));
  }
  // scancode (set 1); ext = tecla extendida
  public static void Sc(ushort sc, bool ext, bool up) { Send(0, sc, 8u | (up ? 2u : 0u) | (ext ? 1u : 0u)); }
  public static void Uni(char c, bool up) { Send(0, (ushort)c, 4u | (up ? 2u : 0u)); }
}
'@
$exe = 'C:\Users\angel\dev\gm-spike\gpui\target\release\spike-gpui.exe'
$ms = 120
function Tap($sc, [switch]$ext, $mods = @()) {
  foreach ($m in $mods) { [K]::Sc($m, $false, $false); Start-Sleep -Milliseconds 20 }
  [K]::Sc($sc, [bool]$ext, $false); Start-Sleep -Milliseconds 30
  [K]::Sc($sc, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [K]::Sc($m, $false, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds $ms
}
function TypeText($s) { foreach ($c in $s.ToCharArray()) { [K]::Uni($c, $false); [K]::Uni($c, $true); Start-Sleep -Milliseconds 15 } }
$SHIFT = 0x2A; $CTRL = 0x1D; $ALT = 0x38
# secuencia: (nombre, accion, bytes esperados)
$tests = @(
  @('acute+a -> a-acute',   { Tap 0x28; Tap 0x1E },                        'c3 a1'),
  @('acute+e -> e-acute',   { Tap 0x28; Tap 0x12 },                        'c3 a9'),
  @('tecla n-tilde',        { Tap 0x27 },                                  'c3 b1'),
  @('diaeresis+u',          { Tap 0x28 -mods @($SHIFT); Tap 0x16 },        'c3 bc'),
  @('circumflex+a',         { Tap 0x1A -mods @($SHIFT); Tap 0x1E },        'c3 a2'),
  @('acute+space',          { Tap 0x28; Tap 0x39 },                        'c2 b4'),
  @('ascii a b',            { Tap 0x1E; Tap 0x30 },                        '61 62'),
  @('Backspace',            { Tap 0x0E },                                  '7f'),
  @('Shift+Enter',          { Tap 0x1C -mods @($SHIFT) },                  '1b 0d'),
  @('Enter',                { Tap 0x1C },                                  '0d'),
  @('Tab',                  { Tap 0x0F },                                  '09'),
  @('Ctrl+C',               { Tap 0x2E -mods @($CTRL) },                   '03'),
  @('Alt+a',                { Tap 0x1E -mods @($ALT) },                    '1b 61'),
  @('Up',                   { Tap 0x48 -ext },                             '1b 5b 41'),
  @('Left',                 { Tap 0x4B -ext },                             '1b 5b 44'),
  @('Escape',               { Tap 0x01 },                                  '1b'),
  @('space',                { Tap 0x39 },                                  '20'),
  # ConPTY (ruta a) descarta el NUL de Ctrl+Espacio; la ruta b lo entrega. Va al final para no desalinear.
  @('Ctrl+Space',           { Tap 0x39 -mods @($CTRL) },                   $(if ($Route -eq 'b') { '00' } else { '' }))
)
$expected = (($tests | ForEach-Object { $_[2] }) -join ' ').Trim()
$n = ($expected -split ' ').Count

& wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null
& wsl.exe -d Ubuntu -- rm -f /tmp/gm-o.txt
$a = @('--route', $Route, '--terminals', '1', '--cmd', 'bash')
if (-not $Tmux) { $a += '--no-tmux' }
$p = Start-Process -FilePath $exe -ArgumentList $a -PassThru
$orig = $null; $h = [IntPtr]::Zero; $tid = 0
try {
  for ($i = 0; $i -lt 60 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh(); $h = $p.MainWindowHandle }
  if ($h -eq [IntPtr]::Zero) { throw 'sin ventana' }
  [K]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [K]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)  # permite SetForegroundWindow
  [void][K]::SetForegroundWindow($h); Start-Sleep -Milliseconds 500
  if ([K]::GetForegroundWindow() -ne $h) { throw 'la ventana no esta en primer plano; no se inyecta nada' }
  $pid2 = 0; $tid = [K]::GetWindowThreadProcessId($h, [ref]$pid2)
  $orig = [K]::GetKeyboardLayout($tid)
  $es = [K]::LoadKeyboardLayout('0000040A', 0)
  [void][K]::PostMessage($h, 0x50, [IntPtr]::Zero, $es); Start-Sleep -Milliseconds 500
  $cur = [K]::GetKeyboardLayout($tid)
  "layout original=0x{0:X} activo=0x{1:X}" -f $orig.ToInt64(), $cur.ToInt64()
  if (($cur.ToInt64() -band 0xFFFF) -ne 0x040A) { throw 'no se pudo activar el teclado espanol en la ventana' }
  Start-Sleep -Seconds ($(if ($Tmux) { 6 } else { 4 }))
  TypeText "stty raw -echo; head -c $n | od -An -tx1 -v > /tmp/gm-o.txt"
  Tap 0x1C; Start-Sleep -Milliseconds 800
  if ($Shot) { & powershell.exe -NoProfile -File "$PSScriptRoot\..\bench\shot.ps1" -Name spike-gpui -Out ($Shot -replace '\.png$','-0.png') }
  foreach ($t in $tests) { & $t[1] }
  Start-Sleep -Milliseconds 800
  if ($Shot) { & powershell.exe -NoProfile -File "$PSScriptRoot\..\bench\shot.ps1" -Name spike-gpui -Out $Shot }
} finally {
  if ($orig -and $h -ne [IntPtr]::Zero) { [void][K]::PostMessage($h, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 300 }
  if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
  & wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null
  & wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null
}
$got = ((& wsl.exe -d Ubuntu -- cat /tmp/gm-o.txt) -join ' ' ) -replace '\s+', ' '
$got = $got.Trim()
"esperado: $expected"
"recibido: $got"
if ($got -eq $expected) { 'RESULTADO: OK' } else { 'RESULTADO: DIFIERE' }
