#!/usr/bin/env bash
# uso: timing.sh <modoPermReq> <modoPreTool> <fichero>  (sesion nueva). Mide hook start -> prompt/resultado en pantalla.
D=/tmp/spike18; S="tmux -L spike18"; ./start.sh; sleep 7
echo "$1" > $D/mode-PermissionRequest; echo "$2" > $D/mode-PreToolUse; rm -f $D/proj/$3
N=$(grep -c "PermissionRequest start" $D/out/log.txt); M=$(grep -c "PreToolUse start" $D/out/log.txt)
$S send-keys -t t -l "Usa la herramienta Write para crear el fichero $3 con el texto hola. No hagas nada mas."; $S send-keys -t t Enter
for i in $(seq 1 100); do sleep 0.1; [ "$(grep -c 'PermissionRequest start\|PreToolUse start' $D/out/log.txt)" -gt $((N+M)) ] && break; done
T0=$(grep "start" $D/out/log.txt | grep -E "PermissionRequest|PreToolUse" | tail -1 | cut -d' ' -f1); echo "hook arranca T0=$T0"
for i in $(seq 1 150); do sleep 0.2; P=$($S capture-pane -p -t t); echo "$P" | grep -qE "Do you want to create|Allowed by|Denied by|hook|Wrote|Rejected" && break; done
echo "pantalla tras $(echo "$(date +%s.%N)-$T0"|bc) s"; $S capture-pane -p -t t | grep -v '^$' | tail -12
