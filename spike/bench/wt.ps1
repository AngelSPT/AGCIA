<#
 wt.ps1 - línea base Windows Terminal (control del spike). Abre UNA ventana nueva con nombre (`wt -w spike`), mide y la cierra
 (mata solo el proceso WindowsTerminal.exe nuevo; no toca las otras ventanas WT del usuario).
 Escenarios:
   startup     1 panel; frío + 10 templados; ventana visible que responde + marcador escrito por el shell dentro del panel
   ram         N paneles (3x2 para 6, 5x2 para 10) con tmux (+claude con -Cmd claude); 60 s reposo; RAM del árbol
   idle        igual que ram pero mide CPU N minutos (por defecto 5)
   throughput  cat 100 MB y seq 1 5000000 x10 con `date +%s%N` en bash (con y sin tmux)
 Ejemplos:
   .\wt.ps1 -Scenario startup
   .\wt.ps1 -Scenario ram -Panes 10 -Cmd claude
   .\wt.ps1 -Scenario idle -Panes 6 -Cmd claude -Minutes 5
   .\wt.ps1 -Scenario throughput
#>
param([Parameter(Mandatory)][ValidateSet('startup','ram','idle','throughput')][string]$Scenario,
  [int]$Panes = 6, [ValidateSet('claude','bash')][string]$Cmd = 'claude', [switch]$NoTmux, [int]$Minutes = 5,
  [string]$OutDir = "$PSScriptRoot\results")
. "$PSScriptRoot\common.ps1"
$wt = 'wt.exe'; $dir = '/home/angel/PROYECTOS/gestor-multiproyecto'
$conf = "$dir/spike/tmux/agm.conf"; $claude = '/home/angel/.local/bin/claude'
$marker = '/mnt/c/Users/angel/dev/gm-spike/bench/wt-ready.marker'; $markerWin = 'C:\Users\angel\dev\gm-spike\bench\wt-ready.marker'
function Kill-Tmux { $ea = $ErrorActionPreference; $ErrorActionPreference = 'Continue'; & wsl.exe -d Ubuntu -- tmux -L agm-wt kill-server 2>&1 | Out-Null; $ErrorActionPreference = $ea }   # sin servidor tmux, wsl.exe escribe en stderr: con 'Stop' era un error terminante

# panel: orden de línea de comandos para wsl.exe
function Pane-Cmd([int]$n, [string]$cmd, [bool]$tmux) {
  $b = @('wsl.exe','-d','Ubuntu','--cd',$dir)
  if ($tmux) { $b += @('tmux','-L','agm-wt','-f',$conf,'new','-A','-s',"wt-$n"); if ($cmd) { $b += $cmd } }
  elseif ($cmd) { $b += @('bash','-ic',$cmd) }
  return $b
}
function Build-Args([int]$N, [string]$cmd, [bool]$tmux, [bool]$max) {
  $a = @(); if ($max) { $a += '-M' }; $a += @('-w','spike')
  $cols = [math]::Ceiling($N / 2.0); if ($N -le 2) { $cols = $N }
  $rows = if ($N -le 2) { 1 } else { 2 }
  $n = 1; $a += @('new-tab','--title','p1') + (Pane-Cmd $n $cmd $tmux)
  for ($c = 1; $c -lt $cols; $c++) { $n++; $s = ($cols - $c) / ($cols - $c + 1.0); $a += @(';','split-pane','-V','-s',([string]::Format([Globalization.CultureInfo]::InvariantCulture,'{0:0.###}',(1 - 1.0 / ($cols - $c + 1)))) ) + (Pane-Cmd $n $cmd $tmux) }
  if ($rows -eq 2) {
    $a += @(';','move-focus','up'); $made = 0
    for ($c = $cols; $c -ge 1 -and $n -lt $N; $c--) {
      $n++; $a += @(';','split-pane','-H') + (Pane-Cmd $n $cmd $tmux)
      if ($c -gt 1 -and $n -lt $N) { $a += @(';','move-focus','up',';','move-focus','left') }
    }
  }
  return $a
}
$cmdline = if ($Cmd -eq 'claude') { $claude } else { '' }
$tmux = -not $NoTmux
$variant = if ($Cmd -eq 'claude') { 'claude' } elseif ($tmux) { 'bash-tmux' } else { 'bash-notmux' }
Kill-Tmux

switch ($Scenario) {
  'startup' {
    $a = @('-w','spike','new-tab','--title','p1','wsl.exe','-d','Ubuntu','--cd',$dir,'bash','-c',"touch $marker; sleep 600")
    & "$PSScriptRoot\startup.ps1" -Exe $wt -ArgList $a -Candidate wt -Route a -Variant bash-notmux -WindowClass CASCADIA_HOSTING_WINDOW_CLASS `
      -ReadyMarker $markerWin -KillNames 'WindowsTerminal' -CloseNewWindows CASCADIA_HOSTING_WINDOW_CLASS -OutDir $OutDir `
      -Notes 'wt.exe -w spike con un panel wsl.exe bash. ready = el shell dentro del panel escribe un marcador (equivalente al primer dato de terminal en las apps).'
  }
  'ram' {
    $a = Build-Args $Panes $cmdline $tmux $true
    & "$PSScriptRoot\ram.ps1" -Exe $wt -ArgList $a -NewProcName WindowsTerminal -Candidate wt -Route a -Terminals $Panes -Variant $variant -OutDir $OutDir -Notes "wt -M -w spike, $Panes paneles, tmux=$tmux, cmd=$variant."
    Kill-Tmux
  }
  'idle' {
    $a = Build-Args $Panes $cmdline $tmux $true
    & "$PSScriptRoot\idle.ps1" -Exe $wt -ArgList $a -NewProcName WindowsTerminal -Candidate wt -Route a -Variant "$variant-$Panes" -Minutes $Minutes -SettleSeconds 60 -OutDir $OutDir -Notes "wt -M -w spike, $Panes paneles, tmux=$tmux, cmd=$variant."
    Kill-Tmux
  }
  'throughput' {
    foreach ($t in @($false, $true)) {
      $lbl = if ($t) { 'tmux' } else { 'notmux' }
      Remove-Item "C:\Users\angel\dev\gm-spike\bench\wt-tp.marker" -ErrorAction SilentlyContinue
      $before = @{}; Get-Process | ForEach-Object { $before[$_.Id] = 1 }
      $script = "$dir/spike/bench/wt-throughput.sh"; $mk = '/mnt/c/Users/angel/dev/gm-spike/bench/wt-tp.marker'
      $inner = @('wsl.exe','-d','Ubuntu','--cd',$dir); if ($t) { $inner += @('tmux','-L','agm-wt','-f',$conf,'new','-A','-s','wt-tp',"bash $script $lbl $mk") } else { $inner += @('bash','-c',"$script $lbl $mk") }
      $p = Start-Candidate $wt (@('-w','spike','new-tab','--title','tp') + $inner)
      $sw = [Diagnostics.Stopwatch]::StartNew()
      while (-not (Test-Path "C:\Users\angel\dev\gm-spike\bench\wt-tp.marker") -and $sw.Elapsed.TotalMinutes -lt 15) { Start-Sleep -Seconds 2 }
      Start-Sleep 2
      $lines = & wsl.exe -d Ubuntu -- cat "/tmp/wt-tp-$lbl.txt"
      foreach ($k in 'cat','seq') {
        $v = @($lines | Where-Object { $_ -like "$k *" } | ForEach-Object { [double]($_.Split(' ')[1]) })
        $mb = if ($k -eq 'cat') { 100.0 } else { 5000000.0 * 0 }   # seq: ~38.9 MB de salida
        $extra = [ordered]@{ variant = $lbl; mb_per_s_p50 = $(if ($k -eq 'cat') { 100 / ((Get-Pct $v 50) / 1000) } else { 38.9 / ((Get-Pct $v 50) / 1000) }); bytes = $(if ($k -eq 'cat') { 104857600 } else { 38888896 }) }
        Write-Result $OutDir "wt-a-throughput-$k-$lbl.json" wt a "throughput-$k" 'ms' $v 'Tiempo total medido con date +%s%N dentro de bash en un panel de Windows Terminal (incluye el render de WT; WT no expone frames ni p99).' $extra
      }
      Get-Process -Name WindowsTerminal -ErrorAction SilentlyContinue | Where-Object { -not $before.ContainsKey($_.Id) } | Stop-Process -Force
      Kill-Tmux
    }
  }
}
