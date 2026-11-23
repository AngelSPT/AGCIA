<# qa31-histwatch.ps1 - QA 31: sondea cada 40 ms el historial del centro de notificaciones del AUMID AGCIA (sin entrada de usuario) y escribe
   «<ms epoch> n=<n>» cada vez que cambia el recuento (y al empezar). Dura -Secs. Mide cuando Windows ACEPTA el toast. #>
param([int]$Secs = 120)
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
function Now { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
$last = -1; $t0 = Get-Date
while (((Get-Date) - $t0).TotalSeconds -lt $Secs) {
  $n = try { @([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('AGCIA')).Count } catch { -2 }
  if ($n -ne $last) { "$(Now) n=$n"; [Console]::Out.Flush(); $last = $n }
  Start-Sleep -Milliseconds 40
}
