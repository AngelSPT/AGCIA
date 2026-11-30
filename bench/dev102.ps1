<#
 dev102.ps1 - demo y mediciones de md_view (story 102) con el ejemplo md_demo (sin proyecto, helper, sesiones ni portapapeles).
 Compilar antes:  cargo build --release -p agm-ui --example md_demo --features test-hooks
   .\dev102.ps1 -Exe C:\x\target\release\examples\md_demo.exe -Md C:\x\docs\manual-usuario.md -Out C:\x\out\102.png [-ScrollTo id] [-Size 1000x800] [-Lines 5000] [-StatsSecs 8] [-WaitMs 2500]
 Captura SOLO la ventana del propio proceso (PrintWindow, sin traerla al frente). Imprime PRIMER_FRAME_MS y los repintados.
 Aborta si el escritorio esta bloqueado.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Md, [string]$Out = '', [string]$ScrollTo = '', [string]$Size = '1000x800', [int]$Lines = 0, [int]$StatsSecs = 0, [int]$WaitMs = 2500, [string]$Theme = '', [string]$Theme2 = '', [string]$Out2 = '')
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$a = @('--file', $Md, '--size', $Size)
if ($ScrollTo) { $a += @('--scroll-to', $ScrollTo) }
if ($Lines -gt 0) { $a += @('--lines', "$Lines") }
if ($Theme) { $a += @('--theme', $Theme) }
if ($Theme2) { $a += @('--theme2', $Theme2, '--theme2-ms', '1500') }
if ($StatsSecs -gt 0) { $a += @('--stats-secs', "$StatsSecs") }
$log = Join-Path $env:TEMP ("agm-md102-" + [guid]::NewGuid().ToString('N') + '.log')
$p = Start-Process -FilePath $Exe -ArgumentList $a -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
try {
  Start-Sleep -Milliseconds $WaitMs
  if ($Out) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out | Out-Host }
  if ($Theme2 -and $Out2) { Start-Sleep -Milliseconds 2500; & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out2 | Out-Host }
  if ($StatsSecs -gt 0) {
    $c0 = (Get-Process -Id $p.Id).TotalProcessorTime.TotalMilliseconds
    Start-Sleep -Seconds ($StatsSecs + 4)
    $c1 = (Get-Process -Id $p.Id).TotalProcessorTime.TotalMilliseconds
    Write-Host ("CPU en reposo: {0:N1} ms en {1} s" -f ($c1 - $c0), ($StatsSecs + 4))
  }
  Get-Content $log | Out-Host
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  # esperar a que el proceso suelte los registros antes de borrarlos (si no, quedan restos en %TEMP%)
  Wait-Process -Id $p.Id -Timeout 10 -ErrorAction SilentlyContinue
  Remove-Item $log, "$log.err" -Force -ErrorAction SilentlyContinue
}
