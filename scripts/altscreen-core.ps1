<#
 altscreen-core.ps1 - equivalente de bench/altscreen.ps1 para agm-core (story 04): conduce el ejemplo `remote`
 (ConPTY + alacritty_terminal, sin UI), ejecuta `less` y vuelca ALT_SCREEN y el texto en 4 momentos.
 Uso: .\altscreen-core.ps1 [-NoTmux] [-Exe C:\...\target\debug\examples\remote.exe] [-OutDir C:\...\alt]
#>
param([switch]$NoTmux, [string]$Exe = 'C:\Users\angel\dev\agm-04\target\debug\examples\remote.exe', [string]$OutDir = "$env:TEMP\agm-alt")
New-Item -ItemType Directory -Force $OutDir | Out-Null
$tag = if ($NoTmux) { 'notmux' } else { 'tmux' }
$sock = "agm-test-alt-$PID"
$cmdf = "$OutDir\cmd-$tag.txt"; Set-Content $cmdf '' -Encoding ASCII
$a = @('--cmd','bash --norc -i','--remote-file',$cmdf,'--socket',$sock)
if ($NoTmux) { $a += '--no-tmux' }
$p = Start-Process $Exe -ArgumentList $a -PassThru -WindowStyle Hidden
function Send($l) { Add-Content $cmdf $l -Encoding ASCII }
function Dump($n) { Send "dump $OutDir\$tag-$n.txt"; Start-Sleep -Milliseconds 700; $t = Get-Content "$OutDir\$tag-$n.txt" -Raw
  "== $tag $n  $(($t -split "`n")[-2])  MAIN_MARK=$($t.Contains('MAIN_MARK'))  less=$($t.Contains('PRETTY_NAME'))" }
Start-Sleep 4; Dump '0-inicio'
Send 'w clear; echo MAIN_MARK\r'; Start-Sleep 1; Dump '1-main'
Send 'w less /etc/os-release\r'; Start-Sleep 2; Dump '2-less'
Send 'w q'; Start-Sleep 2; Dump '3-tras-q'
Send 'quit'; Start-Sleep 2
if (Get-Process -Id $p.Id -ErrorAction SilentlyContinue) { Stop-Process -Id $p.Id -Force }
wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
