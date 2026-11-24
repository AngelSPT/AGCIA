#!/bin/bash
# D3: fila externa real degradada -> abrir -> tarjeta con «sin confirmar» y «Descartar»
R=/home/angel/PROYECTOS/gestor-multiproyecto/.claude/worktrees/agent-ad6f8c1ab68742ba1
OUT=$R/docs/qa/45b/qa
W='C:\Users\angel\dev\dev45b\bench\dev45b.ps1'
PS="powershell.exe -NoProfile -ExecutionPolicy Bypass -File $W"
EXE='C:\Users\angel\dev\dev45bbin\newh\agcia.exe'
shot() { $PS -Cmd shot -A "C:\\Users\\angel\\dev\\dev45b\\$1.png" >/dev/null; cp /mnt/c/Users/angel/dev/dev45b/$1.png $OUT/$1.png; }
export DEV45B_STEP_MS=5000 WSLENV=DEV45B_STEP_MS
$PS -Cmd start -A "$EXE|panel,openext:alicia-agent,panel|/tmp/dev45b/agcia"
sleep 9
shot d3-1-fila-externa-degradada
sleep 14
shot d3-2-tarjeta-tras-abrir
$PS -Cmd info -A 25 > $OUT/log-d3.txt
$PS -Cmd stop
