foreach ($v in 'base','new') {
  $psi = New-Object System.Diagnostics.ProcessStartInfo "C:\Users\angel\dev\qa23-run-$v\agcia.exe", '--licenses'
  $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false
  $p = [System.Diagnostics.Process]::Start($psi)
  $null = $p.StandardOutput.BaseStream.ReadByte(); $p.StandardOutput.Close()
  $err = $p.StandardError.ReadToEnd(); [void]$p.WaitForExit(10000)
  "$v exit=$($p.ExitCode) stderr=[" + $err.Substring(0, [math]::Min(200, $err.Length)).Replace("`n",' ') + "]"
}
