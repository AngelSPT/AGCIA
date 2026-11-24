# lat.ps1 <accion> : ejecuta una accion en el repo de prueba y mide hasta la siguiente linea `git:` del log de la app (epoch ms).
param([Parameter(Mandatory)][string]$Act, [string]$Repo = 'C:\Users\angel\dev\agm-s62-repo', [string]$Log = 'C:\Users\angel\dev\agm-s62-run\local\agm\logs\agm.log')
$g = 'git'
function Last { (Get-Content $Log -Tail 400 | Where-Object { $_ -match '\] git: ' } | Select-Object -Last 1) }
function Now { [long]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) }
Set-Location $Repo
$before = Last
$t0 = Now
switch ($Act) {
  'save-clean' { 'cambio' | Set-Content clean.txt }
  'checkout-clean' { & $g checkout -q -- clean.txt }
  'save-newfile' { 'z' | Set-Content nuevo2.txt }
  'rm-newfile' { Remove-Item nuevo2.txt }
  'stage-mod' { & $g add mod.txt }
  'unstage-mod' { & $g reset -q mod.txt }
}
$deadline = $t0 + 5000
do { Start-Sleep -Milliseconds 25; $now = Last } while ($now -eq $before -and (Now) -lt $deadline)
if ($now -eq $before) { "$Act : SIN refresco en 5 s" } else {
  $ts = [long](($now -split '[\[\]]')[1]); "$Act : refresco a $($ts - $t0) ms -> $(($now -split '\] ')[1])" }
