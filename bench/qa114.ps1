<#
 qa114.ps1 - QA de la story 114: teclado FISICO (SendInput por scancode) SOLO sobre la ventana propia (primer plano comprobado por PID antes de
 cada pulsacion; se aborta sin inyectar si cambia o si el usuario esta usando el equipo). NO pulsa Ctrl+C/X/V (portapapeles) ni Enter sobre
 elementos reales. Estado/LOCALAPPDATA propios, socket tmux propio, siempre --cmd bash, helper del worktree por AGM_HELPER_BIN.
 Escena WSL: /tmp/agm-qa114scene/proj. Requiere agcia.exe con --features test-hooks.
   .\qa114.ps1 -Exe C:\..\agcia.exe -Out C:\..\caps -Part keys|new|newshow|old|shots [-Theme dark|light|vscode]
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [ValidateSet('keys','new','newshow','old','shots','shotsf')][string]$Part = 'keys', [string]$Theme = 'dark', [string]$Helper = '/tmp/agm-qa114scene/iso/agm-helper', [string]$Root = "$env:TEMP\agm-qa114")
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\focus.ps1"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Q114 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static uint FgPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  public static long IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return GetTickCount() - l.t; }
  public static void Sc(ushort sc, bool ext, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u) | (ext ? 1u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
}
'@
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
if ([Q114]::IdleMs() -lt 4000) { throw 'el usuario esta usando el equipo: no se inyecta nada' }
New-Item -ItemType Directory -Force $Out | Out-Null
$sock = 'qa114s'
$log = "$Root\local\agm\logs\agm.log"
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
function LogText { (Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue) -join "`n" }
function Cnt($pat) { @((LogText) -split "`n" | Where-Object { $_ -match $pat }).Count }
function Guard { if ([Q114]::FgPid() -ne $script:p.Id) { for ($k = 0; $k -lt 20 -and [Q114]::FgPid() -ne $script:p.Id; $k++) { try { Set-AppForeground $script:hwnd 1 } catch { Start-Sleep -Seconds 2 } } }; if ([Q114]::FgPid() -ne $script:p.Id) { throw "el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar" } }
function Tap([int]$code, [switch]$ext, [int[]]$mods = @()) {
  Guard
  foreach ($m in $mods) { [Q114]::Sc($m, $false, $false); Start-Sleep -Milliseconds 20 }
  [Q114]::Sc($code, [bool]$ext, $false); Start-Sleep -Milliseconds 40; [Q114]::Sc($code, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [Q114]::Sc($m, $false, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds 350
}
$sc = @{ a=0x1E;b=0x30;c=0x2E;d=0x20;e=0x12;f=0x21;g=0x22;h=0x23;i=0x17;j=0x24;k=0x25;l=0x26;m=0x32;n=0x31;o=0x18;p=0x19;q=0x10;r=0x13;s=0x1F;t=0x14;u=0x16;v=0x2F;w=0x11;x=0x2D;y=0x15;z=0x2C }
function Type-Word([string]$w) { foreach ($ch in $w.ToCharArray()) { if ($ch -eq '-') { Tap 0x35 } elseif ($ch -eq '.') { Tap 0x34 } elseif ($ch -match '[0-9]') { Tap (0x02 + [int][string]$ch - 1) } else { Tap $sc[[string]$ch] } } }
$ESC = 0x01; $BKSP = 0x0E; $F2 = 0x3C; $F5 = 0x3F; $ENTER = 0x1C; $CTRL = 0x1D; $SHIFT = 0x2A; $DEL = 0x53; $DOWN = 0x50; $UP = 0x48
function Shot($name) { & "$PSScriptRoot\shot.ps1" -ProcessId $script:p.Id -Out (Join-Path $Out "114qa-$name.png") | Out-Null }
function Pane { Wsl "tmux -L $sock capture-pane -p -J -t '=${sock}-0:' 2>&1" }
$fails = 0
function Ok($m) { Write-Host "ok:   $m" }
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }

Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
Wsl "tmux -L $sock kill-server 2>/dev/null; true" | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = $Helper
$script = switch ($Part) {
  'keys'    { "theme:$Theme,focustree,expand:src" }
  'new'     { "theme:$Theme,focustree,expand:src" }
  'newshow' { "theme:$Theme,treeignored:show,focustree,expand:src" }
  'old'     { "theme:$Theme,treeignored:show,focustree,expand:src" }
  'shots'   { "theme:$Theme,treeignored:show,expand:src,expand:target,expand:target/debug,focustree,selclick:src/main.rs" }
  'shotsf'  { "theme:$Theme,treeignored:show,focustree,treefilter:tab" }
}
$env:AGM_TEST_STEP_MS = '1200'; $env:AGM_TEST_SCRIPT = $script
$script:p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', '/tmp/agm-qa114scene/proj', '--socket', $sock, '--session', "$sock-0") -PassThru
try {
  $hw = Get-AppWindow $script:p; $script:hwnd = $hw
  Start-Sleep -Seconds (8 + 2 * ($script.Split(',').Count))
  Set-AppForeground $hw; Start-Sleep -Milliseconds 500
  Write-Host "== parte $Part, tema $Theme =="
  if ($Part -eq 'keys') {
    Shot '1-inicial'
    Write-Host 'sin filtro:'
    $r0 = Cnt 'arbol: recargar'; Tap $F5; Start-Sleep -Milliseconds 500
    if ((Cnt 'arbol: recargar') -gt $r0) { Ok 'F5 sin filtro recarga' } else { Fail 'F5 sin filtro' }
    Tap $DOWN -ext; Tap $DOWN -ext
    $d0 = Cnt 'dialogo:'; Tap $DEL -ext; Start-Sleep -Milliseconds 600; Shot '14-supr-sin-filtro'
    if ((Cnt 'dialogo:') -gt $d0) { Ok 'Supr sin filtro abre confirmacion' } else { Fail 'Supr sin filtro' }
    Tap $ESC; Tap $F2; Start-Sleep -Milliseconds 400; Shot '15-f2-sin-filtro'; Tap $ESC; Start-Sleep -Milliseconds 300; Shot '15b-f2-esc'
    Write-Host 'con filtro:'
    Type-Word 'tab'; Start-Sleep -Milliseconds 500; Shot '2-filtro-tab'
    $pane = Pane
    if ($pane -notmatch 'tab') { Ok 'la letra no se cuela al terminal (pane sin tab)' } else { Fail "se colo al terminal: $pane" }
    Tap $DOWN -ext; Tap $DOWN -ext; Shot '3-down'
    $r0 = Cnt 'arbol: recargar'; Tap $F5; Start-Sleep -Milliseconds 600
    if ((Cnt 'arbol: recargar') -gt $r0) { Ok 'F5 con filtro abierto recarga' } else { Fail 'F5 con filtro no recargo' }; Shot '4-f5'
    Tap $F2; Start-Sleep -Milliseconds 400; Shot '5-f2'; Tap $ESC; Start-Sleep -Milliseconds 300; Shot '6-f2-esc'
    $d0 = Cnt 'dialogo:'; Tap $DEL -ext; Start-Sleep -Milliseconds 600; Shot '7-supr'
    if ((Cnt 'dialogo:') -gt $d0) { Ok 'Supr con filtro abierto abre la confirmacion' } else { Fail 'Supr con filtro no abrio dialogo' }
    Tap $ESC; Start-Sleep -Milliseconds 400; Shot '8-supr-esc'
    Type-Word 'x'; Start-Sleep -Milliseconds 300
    Tap 0x03 -mods @($CTRL); Start-Sleep -Milliseconds 300; Shot '9-ctrl2'
    Tap $BKSP; Shot '10-bksp'
    Tap $DOWN -ext -mods @($SHIFT); Shot '11-shift-down'
    Tap $ESC; Start-Sleep -Milliseconds 400; Shot '12-esc1'
    Tap $ESC; Start-Sleep -Milliseconds 400; Shot '13-esc2'
    Type-Word 'q'; Start-Sleep -Milliseconds 400
    $pane = Pane
    if ($pane -match 'q') { Ok '2do Esc devolvio el foco al terminal (la q llega al terminal)' } else { Fail '2do Esc no devolvio el foco' }
    Shot '16-final'
    $left = Wsl 'cd /tmp/agm-qa114scene/proj; ls src docs | tr -s "\n" " "'
    Write-Host "archivos tras la prueba: $left"
    if ($left -match 'main.rs' -and $left -match 'table.rs' -and $left -match 'readme.md') { Ok 'no se elimino nada (Esc cancelo)' } else { Fail 'faltan archivos' }
  }
  if ($Part -in 'new', 'newshow') {
    Shot '20-antes'
    Tap 0x31 -mods @($CTRL); Start-Sleep -Milliseconds 600
    Shot '21-nuevo'
    $nm = if ($Part -eq 'new') { 'captura-2.png' } else { 'captura-3.png' }
    Type-Word $nm; Start-Sleep -Milliseconds 300; Tap $ENTER; Start-Sleep -Seconds 4
    Shot "22-$Part-resultado"
    Write-Host ("en disco: " + (Wsl 'ls /tmp/agm-qa114scene/proj'))
  }
  if ($Part -in 'old', 'shots', 'shotsf') { Start-Sleep -Seconds 3; Shot "30-$Part-$Theme" }
  Write-Host "FALLOS: $fails"
} finally {
  Stop-Process -Id $script:p.Id -Force -ErrorAction SilentlyContinue
  Wsl "tmux -L $sock kill-server 2>/dev/null; true" | Out-Null
  Copy-Item $log "$Out\agm-$Part-$Theme.log" -ErrorAction SilentlyContinue
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
