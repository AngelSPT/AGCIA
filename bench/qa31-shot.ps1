<# qa31-shot.ps1 - QA 31: espera a que el historial de AGCIA gane un toast y captura SOLO la esquina inferior derecha de la pantalla principal
   (zona del aviso emergente de Windows) a +250 ms y +1500 ms. Sin entrada de usuario. Uso: -Out <prefijo.png> -Secs 60 #>
param([string]$Out = 'C:\Users\angel\dev\qa31-run\toast', [int]$Secs = 60)
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
function N { try { @([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('AGCIA')).Count } catch { 0 } }
function Shot($f) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $w = 520; $h = 300
  $bmp = New-Object System.Drawing.Bitmap $w, $h; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Right - $w, $b.Bottom - $h - 40, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($f, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
$n0 = N; $t0 = Get-Date
while (((Get-Date) - $t0).TotalSeconds -lt $Secs) {
  if ((N) -gt $n0) { Start-Sleep -Milliseconds 250; Shot "$Out-1.png"; Start-Sleep -Milliseconds 1250; Shot "$Out-2.png"; "capturado n=$(N)"; break }
  Start-Sleep -Milliseconds 40
}
