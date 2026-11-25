param([string]$Mode, [string]$Arg = '')
Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing
switch ($Mode) {
  'text' { [System.Windows.Forms.Clipboard]::SetText([IO.File]::ReadAllText($Arg, [Text.Encoding]::UTF8)) }
  'image' { $b = New-Object System.Drawing.Bitmap 120, 80; [System.Windows.Forms.Clipboard]::SetImage($b) }
  'files' { $c = New-Object System.Collections.Specialized.StringCollection; foreach ($f in ($Arg -split '\|')) { [void]$c.Add($f) }; [System.Windows.Forms.Clipboard]::SetFileDropList($c) }
  'clear' { [System.Windows.Forms.Clipboard]::Clear() }
}
