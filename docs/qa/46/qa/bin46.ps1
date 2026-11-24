param([switch]$Delete)
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$dir = "C:\`$Recycle.Bin\$sid"
Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '$I*' } | ForEach-Object {
  $b = [IO.File]::ReadAllBytes($_.FullName)
  if ($b.Length -lt 28) { return }
  $path = [Text.Encoding]::Unicode.GetString($b, 24, $b.Length - 24).TrimEnd([char]0)
  $r = '$R' + $_.Name.Substring(2)
  $match = ($path -like '*agm-fsops46-*') -or ($path -like '*qa46-*') -or ($path -like '*agm46-papelera*')
  "{0} -> {1} {2}" -f $_.Name, $path, $(if ($match) { '[MIO/DEV46]' } else { '' })
  if ($match -and $Delete) {
    Remove-Item -LiteralPath (Join-Path $dir $r) -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
    "   eliminado $r y $($_.Name)"
  }
}
