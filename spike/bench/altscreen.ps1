<#
 altscreen.ps1 - investiga la pantalla alternativa con y sin tmux en spike-gpui (modo remoto): lanza bash (con o sin tmux),
 ejecuta `less` (usa ESC[?1049h) y vuelca el estado ALT_SCREEN de la rejilla y el texto en 4 momentos.
 Uso: .\altscreen.ps1 -Route a|b [-NoTmux] -OutDir C:\...\alt
#>
param([string]$Route = 'a', [switch]$NoTmux, [string]$OutDir = 'C:\Users\angel\dev\alt')
New-Item -ItemType Directory -Force $OutDir | Out-Null
$tag = "$Route-" + $(if ($NoTmux) { 'notmux' } else { 'tmux' })
$cmdf = "$OutDir\cmd-$tag.txt"; Set-Content $cmdf '' -Encoding ASCII
wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null; wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null
$a = @('--terminals','1','--cmd','bash','--route',$Route,'--bench','remote','--remote-file',$cmdf,'--no-tree')
if ($NoTmux) { $a += '--no-tmux' }
$p = Start-Process 'C:\Users\angel\dev\gm-spike\gpui\target\release\spike-gpui.exe' -ArgumentList $a -PassThru
function Send($l) { Add-Content $cmdf $l -Encoding ASCII }
function Dump($n) { Send "dump $OutDir\$tag-$n.txt"; Start-Sleep -Milliseconds 700; "== $tag $n"; Get-Content "$OutDir\$tag-$n.txt" | Select-Object -First 3; $t = (Get-Content "$OutDir\$tag-$n.txt" -Raw); "MAIN_MARK visible: " + $t.Contains('MAIN_MARK') + "  less visible: " + ($t.Contains('PRETTY_NAME') -or $t.Contains('/etc/os-release')) }
Start-Sleep 6; Dump '0-inicio'
Send 'w clear; echo MAIN_MARK\r'; Start-Sleep 1; Dump '1-main'
Send 'w less /etc/os-release\r'; Start-Sleep 2; Dump '2-less'
Send 'w q'; Start-Sleep 2; Dump '3-tras-q'
Send 'quit'; Start-Sleep 2
if (Get-Process -Id $p.Id -ErrorAction SilentlyContinue) { Stop-Process -Id $p.Id -Force }
wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null; wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null
