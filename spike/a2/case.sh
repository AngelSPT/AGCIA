#!/usr/bin/env bash
# uso: case.sh <modoPermReq> <modoPreTool> "<prompt>" [espera_s]  -> imprime pantalla final
D=/tmp/spike18; S="tmux -L spike18"
echo "${1}" > $D/mode-PermissionRequest; echo "${2}" > $D/mode-PreToolUse
rm -f $D/proj/*.txt 2>/dev/null
date +%s.%N >> $D/out/log.txt; echo "--- CASE perm=$1 pre=$2 prompt=$3" >> $D/out/log.txt
$S send-keys -t t -l "$3"; sleep 0.5; $S send-keys -t t Enter
sleep "${4:-25}"
$S capture-pane -p -t t | grep -v '^$' | tail -${5:-18}
