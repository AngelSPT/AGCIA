<#
 s83-latswap.ps1 - Story 83: NFR-2 (`--bench latency`, gate38) con etiqueta propia y, opcionalmente, el ORDEN invertido (el binario nuevo va primero
 en cada ronda) para descartar sesgo de orden. Con -Swap, en los JSON la etiqueta «base» es el binario NUEVO (v1.5) y «new» es el BASE (v1.4).
   .\s83-latswap.ps1 -Tag s83sw -Swap     # orden invertido
   .\s83-latswap.ps1 -Tag s83b            # orden normal, otra serie
#>
param([int]$Rounds = 5, [string]$Tag = 's83sw', [switch]$Swap)
$B = "$env:TEMP\agm-d83-base\agcia.exe"; $N = "$env:TEMP\agm-d83-new\agcia.exe"
if ($Swap) { $x = $B; $B = $N; $N = $x }
& "$PSScriptRoot\gate38.ps1" -What latency -Base $B -New $N -Rounds $Rounds -Tag $Tag -Root "$env:TEMP\agm-d83-g"
