# Prueba de Unicode por VK_PACKET (story 06): SendInput con KEYEVENTF_UNICODE (lo que usan el panel de emojis, el dictado
# y muchos IME). Cada caracter debe llegar a la PTY como UTF-8 correcto, una sola vez.
# IMPORTANTE (causa del "mojibake" de QA 05): Windows PowerShell 5.1 lee un .ps1 SIN BOM como cp1252, asi que un literal
# "日" dentro del script se convertia en U+00E6 U+2014 U+00A5 ANTES de inyectarse; la app lo codificaba fiel a UTF-8
# (c3 a6 e2 80 94 c2 a5). Por eso este script guarda los caracteres como puntos de codigo ([char]0x65E5), sin literales no ASCII.
# El caso 'control-cp1252' reproduce a proposito el error del harness y debe dar justo esos bytes.
# uso: powershell -File bench\unicode-test.ps1 [-Exe <ruta agm-app.exe>]
param([string]$Exe = 'C:\Users\angel\dev\agm\target\release\agm-app.exe')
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
$ms = 120
function TypeText($s) { foreach ($c in $s.ToCharArray()) { [K]::Uni($c, $false); [K]::Uni($c, $true); Start-Sleep -Milliseconds 15 } }
function UC([int[]]$cps) { -join ($cps | ForEach-Object { [char]::ConvertFromUtf32($_) }) }
# (nombre, texto por puntos de codigo, bytes UTF-8 esperados)
$tests = @(
  @('n-tilde U+00F1',        (UC 0xF1),                        'c3 b1'),
  @('e-acute U+00E9',        (UC 0xE9),                        'c3 a9'),
  @('euro U+20AC',           (UC 0x20AC),                      'e2 82 ac'),
  @('CJK U+65E5 U+672C U+8A9E', (UC 0x65E5,0x672C,0x8A9E),    'e6 97 a5 e6 9c ac e8 aa 9e'),
  @('emoji U+1F600 (par subrogado)', (UC 0x1F600),             'f0 9f 98 80'),
  @('control-cp1252 (el error del harness)', (UC 0xE6,0x2014,0xA5), 'c3 a6 e2 80 94 c2 a5'),
  @('ascii abc',             'abc',                            '61 62 63')
)
$expected = (($tests | ForEach-Object { $_[2] }) -join ' ').Trim()
$n = ($expected -split ' ').Count
$out = '/tmp/agm-uni-o.txt'
& wsl.exe -d Ubuntu -- rm -f $out
$env:AGM_STATE_DIR = Join-Path $env:TEMP 'agm-test-state06'  # no tocar %APPDATA%\agm real
$p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--no-tmux', '--cwd', '/tmp') -PassThru
$h = [IntPtr]::Zero
try {
  for ($i = 0; $i -lt 60 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh(); $h = $p.MainWindowHandle }
  if ($h -eq [IntPtr]::Zero) { throw 'sin ventana' }
  [K]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [K]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
  [void][K]::SetForegroundWindow($h); Start-Sleep -Milliseconds 500
  if ([K]::GetForegroundWindow() -ne $h) { throw 'la ventana no esta en primer plano; no se inyecta nada' }
  Start-Sleep -Seconds 4
  TypeText "stty raw -echo; head -c $n | od -An -tx1 -v > $out"
  [K]::Sc(0x1C, $false, $false); [K]::Sc(0x1C, $false, $true); Start-Sleep -Milliseconds 800
  foreach ($t in $tests) { TypeText $t[1]; Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 800
} finally {
  if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}
$got = ((& wsl.exe -d Ubuntu -- cat $out) -join ' ' ) -replace '\s+', ' '
$got = $got.Trim()
"esperado: $expected"
"recibido: $got"
if ($got -eq $expected) { 'RESULTADO: OK' } else { 'RESULTADO: DIFIERE'; exit 1 }
