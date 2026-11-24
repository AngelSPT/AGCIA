#!/bin/bash
# QA 45b D3: permiso sintético (hook real al helper aislado) -> a los 120 s «Desconocido · sin confirmar» -> `openext` -> tarjeta con «sin confirmar» y «Descartar»
R=/home/angel/PROYECTOS/gestor-multiproyecto/.claude/worktrees/agent-ab8658677e37934a3
OUT=$R/docs/qa/45b/r1
PS="powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\\Users\\angel\\dev\\qa45bs\\bench\\qa45b.ps1"
EXE='C:\Users\angel\dev\qa45bbin\new\agcia.exe'
shot() { $PS -Cmd shot -A "C:\\Users\\angel\\dev\\qa45bs\\$1.png" >/dev/null; cp /mnt/c/Users/angel/dev/qa45bs/$1.png $OUT/$1.png; }
export DEV45_STEP_MS=${STEP:-70000} WSLENV=DEV45_STEP_MS
$PS -Cmd start -A "$EXE|panel,openext:alicia-agent,panel|/tmp/qa45b/agcia"
sleep 6
( $R/bench/runqa45b.sh perm allow /tmp/qa45b/alicia-agent sess-d3 > $OUT/hook-d3.txt 2>&1 ) &
sleep 100
shot d3-1-panel-visible-100s
sleep 1
shot d3-2-135s
sleep 125
shot d3-3-tarjeta-panel
$PS -Cmd info -A 60 > $OUT/log-d3.txt
$PS -Cmd stop
