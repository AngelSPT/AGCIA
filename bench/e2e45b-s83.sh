#!/bin/bash
# uso: e2e45b.sh <variante: newh|baseh> <tag>
V=$1; T=$2
R=/home/angel/PROYECTOS/gestor-multiproyecto/.claude/worktrees/agent-ad6f8c1ab68742ba1
OUT=$R/docs/qa/45b/qa
W='C:\Users\angel\dev\dev45b\bench\dev45b.ps1'
PS="powershell.exe -NoProfile -ExecutionPolicy Bypass -File $W"
EXE="C:\\Users\\angel\\dev\\dev45bbin\\$V\\agcia.exe"
shot() { $PS -Cmd shot -A "C:\\Users\\angel\\dev\\dev45b\\$1.png" >/dev/null; cp /mnt/c/Users/angel/dev/dev45b/$1.png $OUT/$1.png; }
$PS -Cmd start -A "$EXE||/tmp/dev45b/agcia"
sleep 8
( $R/bench/run45b.sh perm allow /tmp/dev45b/alicia-agent sess-45b-$T > $OUT/hook-$T.txt 2>&1 ) &
sleep 5
shot $T-1-permiso-panel-oculto
sleep 100
$PS -Cmd info -A 80 > $OUT/log-$T-a.txt
sleep 35
shot $T-2-135s
$PS -Cmd info -A 80 > $OUT/log-$T.txt
sleep 20
$PS -Cmd info -A 6 >> $OUT/log-$T.txt
$PS -Cmd stop
