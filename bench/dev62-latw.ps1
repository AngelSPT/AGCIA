# latw.ps1 <accion> : como lat.ps1 para el repo WSL (t0 = date +%s%3N dentro de WSL justo antes del cambio).
param([Parameter(Mandatory)][string]$Act, [string]$Log = 'C:\Users\angel\dev\agm-s62-run\local\agm\logs\agm.log')
function Last { (Get-Content $Log -Tail 400 | Where-Object { $_ -match '\] git: ' } | Select-Object -Last 1) }
$before = Last
$cmd = switch ($Act) {
  'save-clean' { 'echo cambio > clean.txt' }
  'checkout-clean' { 'git checkout -q -- clean.txt' }
}
$tA = [long]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()); $null = wsl.exe -d Ubuntu -- bash -c "cd ~/agm-s62-wslrepo && $cmd"; $t0 = [long]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()); "wsl.exe tardo $($t0 - $tA) ms"
$deadline = [long]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) + 5000
do { Start-Sleep -Milliseconds 25; $now = Last } while ($now -eq $before -and [long]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) -lt $deadline)
if ($now -eq $before) { "$Act : SIN refresco en 5 s" } else { $ts = [long](($now -split '[\[\]]')[1]); "$Act : refresco a $($ts - $t0) ms desde el retorno de wsl.exe (// $ts - $tA) ms desde su lanzamiento) -> $(($now -split '\] ')[1])" }
