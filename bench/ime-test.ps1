# Prueba de entrada de texto de agm-app (story 05): teclas muertas, AltGr y teclas especiales inyectadas con SendInput
# por scancode, con la distribucion espanola (040A) o latinoamericana (080A). Cada tecla debe llegar a la PTY exactamente una vez.
# uso: powershell -File bench\ime-test.ps1 [-Layout 040A|080A] [-Exe <ruta agm-app.exe>] [-Shot <png>]
# Carga la distribucion SOLO en la ventana de la app (WM_INPUTLANGCHANGEREQUEST) y restaura la original al terminar.
param([ValidateSet('040A','080A')][string]$Layout = '040A', [string]$Exe = 'C:\Users\angel\dev\agm\target\release\agm-app.exe', [string]$Shot = '')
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
function Tap($sc, [switch]$ext, $mods = @(), [switch]$altgr) {
  # AltGr real = LCtrl + RAlt (extendida)
  if ($altgr) { [K]::Sc(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [K]::Sc(0x38, $true, $false); Start-Sleep -Milliseconds 20 }
  foreach ($m in $mods) { [K]::Sc($m, $false, $false); Start-Sleep -Milliseconds 20 }
  [K]::Sc($sc, [bool]$ext, $false); Start-Sleep -Milliseconds 30
  [K]::Sc($sc, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [K]::Sc($m, $false, $true); Start-Sleep -Milliseconds 20 }
  if ($altgr) { [K]::Sc(0x38, $true, $true); Start-Sleep -Milliseconds 20; [K]::Sc(0x1D, $false, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds $ms
}
function TypeText($s) { foreach ($c in $s.ToCharArray()) { [K]::Uni($c, $false); [K]::Uni($c, $true); Start-Sleep -Milliseconds 15 } }
$SHIFT = 0x2A; $CTRL = 0x1D; $ALT = 0x38
# scancodes (set 1) de cada distribucion para las teclas probadas
if ($Layout -eq '040A') {
  $tests = @(
    @('acute+a  -> a-acute',     { Tap 0x28; Tap 0x1E },                       'c3 a1'),
    @('acute+e  -> e-acute',     { Tap 0x28; Tap 0x12 },                       'c3 a9'),
    @('~ muerta (AltGr+4)+n',    { Tap 0x05 -altgr; Tap 0x31 },                'c3 b1'),
    @('diaeresis+u',             { Tap 0x28 -mods @($SHIFT); Tap 0x16 },       'c3 bc'),
    @('circumflex+a',            { Tap 0x1A -mods @($SHIFT); Tap 0x1E },       'c3 a2'),
    @('tecla n-tilde',           { Tap 0x27 },                                 'c3 b1'),
    @('acute+space',             { Tap 0x28; Tap 0x39 },                       'c2 b4'),
    @('AltGr+2 = @',             { Tap 0x03 -altgr },                          '40'),
    @('AltGr+3 = #',             { Tap 0x04 -altgr },                          '23'),
    @('AltGr+0x28 = {',          { Tap 0x28 -altgr },                          '7b'),
    @('AltGr+0x2B = }',          { Tap 0x2B -altgr },                          '7d'),
    @('~ (AltGr+4, espacio)',    { Tap 0x05 -altgr; Tap 0x39 },                '7e')
  )
} else {
  $tests = @(
    @('acute+a  -> a-acute',     { Tap 0x1A; Tap 0x1E },                       'c3 a1'),
    @('acute+e  -> e-acute',     { Tap 0x1A; Tap 0x12 },                       'c3 a9'),
    @('~ (AltGr + "+") y n',     { Tap 0x1B -altgr; Tap 0x31 },                '7e 6e'),
    @('diaeresis+u',             { Tap 0x1A -mods @($SHIFT); Tap 0x16 },       'c3 bc'),
    @('circumflex(AltGr+{)+a',   { Tap 0x28 -altgr; Tap 0x1E },                'c3 a2'),
    @('tecla n-tilde',           { Tap 0x27 },                                 'c3 b1'),
    @('acute+space',             { Tap 0x1A; Tap 0x39 },                       'c2 b4'),
    @('AltGr+Q = @',             { Tap 0x10 -altgr },                          '40'),
    @('Shift+3 = #',             { Tap 0x04 -mods @($SHIFT) },                 '23'),
    @('tecla { (0x28)',          { Tap 0x28 },                                 '7b'),
    @('tecla } (0x2B)',          { Tap 0x2B },                                 '7d'),
    @('~ (AltGr + "+")',         { Tap 0x1B -altgr },                          '7e')
  )
}
# teclas especiales y ASCII (comunes): ninguna debe duplicarse ni perderse
$tests += @(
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
  @('space',                { Tap 0x39 },                                  '20')
)
$expected = (($tests | ForEach-Object { $_[2] }) -join ' ').Trim()
$n = ($expected -split ' ').Count

$out = '/tmp/agm-ime-o.txt'
& wsl.exe -d Ubuntu -- rm -f $out
# Aislamiento (story 16): estado Y log de prueba. La app escribe en %LOCALAPPDATA%\agm\logs\agm.log y en AGM_STATE_DIR; ambos van a una
# carpeta temporal de prueba y el entorno real se restaura justo tras lanzar la app (wsl.exe y el resto ven el LOCALAPPDATA real).
$TestRoot = Join-Path $env:TEMP 'agm-test-ime'
$realLog = Join-Path $env:LOCALAPPDATA 'agm\logs\agm.log'
$realHash = if (Test-Path $realLog) { (Get-FileHash $realLog -Algorithm SHA256).Hash } else { 'ausente' }
$envBak = @{ S = $env:AGM_STATE_DIR; L = $env:LOCALAPPDATA }
New-Item -ItemType Directory -Force "$TestRoot\state", "$TestRoot\la" | Out-Null
$env:AGM_STATE_DIR = "$TestRoot\state"; $env:LOCALAPPDATA = "$TestRoot\la"
$p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--no-tmux', '--cwd', '/tmp') -PassThru
$env:AGM_STATE_DIR = $envBak.S; $env:LOCALAPPDATA = $envBak.L
$orig = $null; $h = [IntPtr]::Zero; $tid = 0
try {
  for ($i = 0; $i -lt 60 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh(); $h = $p.MainWindowHandle }
  if ($h -eq [IntPtr]::Zero) { throw 'sin ventana' }
  [K]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [K]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)  # permite SetForegroundWindow
  [void][K]::SetForegroundWindow($h); Start-Sleep -Milliseconds 500
  if ([K]::GetForegroundWindow() -ne $h) { throw 'la ventana no esta en primer plano; no se inyecta nada' }
  $pid2 = 0; $tid = [K]::GetWindowThreadProcessId($h, [ref]$pid2)
  $orig = [K]::GetKeyboardLayout($tid)
  $lay = [K]::LoadKeyboardLayout("0000$Layout", 0)
  [void][K]::PostMessage($h, 0x50, [IntPtr]::Zero, $lay); Start-Sleep -Milliseconds 500
  $cur = [K]::GetKeyboardLayout($tid)
  "layout original=0x{0:X} activo=0x{1:X}" -f $orig.ToInt64(), $cur.ToInt64()
  if (($cur.ToInt64() -band 0xFFFF) -ne [Convert]::ToInt32($Layout, 16)) { throw "no se pudo activar la distribucion $Layout en la ventana" }
  Start-Sleep -Seconds 4
  TypeText "stty raw -echo; head -c $n | od -An -tx1 -v > $out"
  Tap 0x1C; Start-Sleep -Milliseconds 800
  if ($Shot) { & powershell.exe -NoProfile -File "$PSScriptRoot\shot.ps1" -ProcessId $($p.Id) -Out ($Shot -replace '\.png$','-0.png') }
  foreach ($t in $tests) { & $t[1] }
  Start-Sleep -Milliseconds 800
  if ($Shot) { & powershell.exe -NoProfile -File "$PSScriptRoot\shot.ps1" -ProcessId $($p.Id) -Out $Shot }
} finally {
  if ($orig -and $h -ne [IntPtr]::Zero) { [void][K]::PostMessage($h, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 300 }
  if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}
$got = ((& wsl.exe -d Ubuntu -- cat $out) -join ' ' ) -replace '\s+', ' '
$got = $got.Trim()
"distribucion: $Layout"
"esperado: $expected"
"recibido: $got"
if ($got -eq $expected) { 'RESULTADO: OK' } else { 'RESULTADO: DIFIERE'; exit 1 }
