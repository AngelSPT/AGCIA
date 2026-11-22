# qa34-d4.ps1 - QA 34 ronda 2: AGM_HELPER_BIN solo con test-hooks y sin residuos /tmp/agm-iso-*. Uso: qa34-d4.ps1 -Exe <agcia.exe> [-Bin /tmp/qa34/agm-helper]
param([Parameter(Mandatory)][string]$Exe, [string]$Bin = '/tmp/qa34/agm-helper', [string]$Root = 'C:\Users\angel\dev\qa34-d4')
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
wsl.exe -d Ubuntu -- bash -c "mkdir -p /tmp/qa34d; tmux -L qa34d kill-server 2>/dev/null; ls -d /tmp/agm-iso-* 2>/dev/null | sort > /tmp/qa34d/before.txt; true" | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = $Bin
$p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', '/tmp/qa34d', '--socket', 'qa34d', '--session', 'qa34d-0') -PassThru
Start-Sleep -Seconds 8
Write-Host "== helpers en ejecucion (WSL) =="
wsl.exe -d Ubuntu -- bash -c "ps -eo pid,args | grep -E 'agm-helper' | grep -v grep | cut -c1-140; echo '-- nuevos agm-iso durante la ejecucion:'; ls -d /tmp/agm-iso-* 2>/dev/null | sort | comm -13 /tmp/qa34d/before.txt - "
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
Write-Host "== tras cerrar la app =="
wsl.exe -d Ubuntu -- bash -c "echo '-- agm-iso nuevos que quedan:'; ls -d /tmp/agm-iso-* 2>/dev/null | sort | comm -13 /tmp/qa34d/before.txt - ; echo '-- helpers vivos:'; ps -eo pid,args | grep -E 'agm-helper' | grep -v grep | cut -c1-120; tmux -L qa34d kill-server 2>/dev/null; true"
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
