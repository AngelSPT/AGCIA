param([string]$Dir = 'C:\Users\angel\dev\agm-s62-repo')
$ErrorActionPreference = 'Stop'
Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $Dir, "$Dir\sub", "$Dir\cleandir", "$Dir\build", "$Dir\ramas" | Out-Null
Set-Location $Dir
$g = 'git'
& $g init -q -b main 2>&1 | Out-Null
& $g config user.name t; & $g config user.email t@t; & $g config core.autocrlf false
"*.log`nbuild/`n" | Set-Content .gitignore -Encoding ASCII
'a' | Set-Content clean.txt; 'a' | Set-Content mod.txt; 'a' | Set-Content del.txt; 'a' | Set-Content ren_old.txt
'a' | Set-Content conf.txt; 'a' | Set-Content sub\inner.txt; 'a' | Set-Content cleandir\ok.txt
& $g add -A; & $g commit -q -m base
& $g checkout -q -b otra
'otra' | Set-Content conf.txt; & $g commit -q -am otra
& $g checkout -q main
'main' | Set-Content conf.txt; & $g commit -q -am main
& $g merge otra 2>&1 | Out-Null     # conflicto en conf.txt
'main' | Set-Content conf.txt -NoNewline; "<<<<<<< HEAD`nmain`n=======`notra`n>>>>>>> otra" | Set-Content conf.txt
# estados
'b' | Set-Content mod.txt
Remove-Item del.txt
& $g mv ren_old.txt ren_new.txt
'n' | Set-Content new.txt
'n' | Set-Content added.txt; & $g add added.txt
'b' | Set-Content sub\inner.txt
'x' | Set-Content debug.log
'x' | Set-Content build\out.bin
& $g status --short
