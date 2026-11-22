<#
 altscreen.ps1 - pantalla alternativa con y sin tmux en AGCIA (story 06): lanza bash (con o sin tmux, socket propio), ejecuta `less`
 (usa ESC[?1049h) y vuelca el estado ALT_SCREEN de la rejilla y el texto en 4 momentos (modo remoto --remote-file).
 Uso: .\altscreen.ps1 [-NoTmux] [-Exe ...\agcia.exe] -OutDir C:\...\alt
 Salida: <tag>-N-*.txt en OutDir y lineas "MAIN_MARK visible / less visible" por momento. Cierra la app y el socket tmux propio.
#>
param([switch]$NoTmux, [string]$Exe = 'C:\Users\angel\dev\agm\target\release\agcia.exe', [string]$OutDir = 'C:\Users\angel\dev\alt', [string]$Socket = 'agm06alt')
New-Item -ItemType Directory -Force $OutDir | Out-Null
$tag = if ($NoTmux) { 'notmux' } else { 'tmux' }
$cmdf = "$OutDir\cmd-$tag.txt"; Set-Content $cmdf '' -Encoding ASCII
wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null
$a = @('--cmd','bash','--cwd','/tmp','--socket',$Socket,'--session',"$Socket-0",'--remote-file',$cmdf)
if ($NoTmux) { $a += '--no-tmux' }
$env:AGM_STATE_DIR = Join-Path $env:TEMP 'agm-test-state06'  # no tocar %APPDATA%\agm real
$env:LOCALAPPDATA = Join-Path $env:TEMP 'agm-test-local06'; New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null  # story 36: tampoco el %LOCALAPPDATA%\agm real (logs)
$p = Start-Process $Exe -ArgumentList $a -PassThru
function Send($l) { for ($k = 0; $k -lt 10; $k++) { try { Add-Content $cmdf $l -Encoding UTF8 -ErrorAction Stop; return } catch { Start-Sleep -Milliseconds 40 } } }
function Dump($n) { Send "dump $OutDir\$tag-$n.txt"; Start-Sleep -Milliseconds 700; "== $tag $n"; Get-Content "$OutDir\$tag-$n.txt" | Select-Object -First 3; $t = (Get-Content "$OutDir\$tag-$n.txt" -Raw); "MAIN_MARK visible: " + $t.Contains('MAIN_MARK') + "  less visible: " + ($t.Contains('PRETTY_NAME') -or $t.Contains('/etc/os-release')) }
try {
  Start-Sleep 6; Dump '0-inicio'
  Send 'w clear; echo MAIN_MARK\r'; Start-Sleep 1; Dump '1-main'
  Send 'w less /etc/os-release\r'; Start-Sleep 2; Dump '2-less'
  Send 'w q'; Start-Sleep 2; Dump '3-tras-q'
  Send 'quit'; Start-Sleep 2
} finally {
  if (Get-Process -Id $p.Id -ErrorAction SilentlyContinue) { Stop-Process -Id $p.Id -Force }
  wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null
}
