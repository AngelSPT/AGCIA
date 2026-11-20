#!/usr/bin/env bash
# Hook de spike A2: registra stdin y responde segun el modo en $SPIKE_DIR/mode-<evento>.
# Modos: delay<N>-<allow|deny> | none | allow | deny | ask | bad | extra | sleep<N> (duerme N s, sin salida)
EVT="${1:?evento}"; SPIKE_DIR="${SPIKE_DIR:-/tmp/spike18}"; mkdir -p "$SPIKE_DIR/out"
T0=$(date +%s.%N); N=$(date +%s%N)
cat > "$SPIKE_DIR/out/$N-$EVT.json"
echo "$T0 $EVT start" >> "$SPIKE_DIR/out/log.txt"
MODE=$(cat "$SPIKE_DIR/mode-$EVT" 2>/dev/null || echo none)
# modo delay<N>-<allow|deny>: espera N s y luego decide
if [[ "$MODE" == delay* ]]; then D=${MODE#delay}; sleep "${D%%-*}"; MODE=${D#*-}; fi
case "$EVT:$MODE" in
  PermissionRequest:allow) echo '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}';;
  PermissionRequest:deny)  echo '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Denegado por AGCIA spike"}}}';;
  PermissionRequest:extra) echo '{"campoInventado":1,"hookSpecificOutput":{"hookEventName":"PermissionRequest","campoNuevo":"x","decision":{"behavior":"allow","otro":true}}}';;
  PreToolUse:allow) echo '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","permissionDecisionReason":"spike allow"}}';;
  PreToolUse:deny)  echo '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"spike deny"}}';;
  PreToolUse:ask)   echo '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"ask","permissionDecisionReason":"spike ask"}}';;
  *:bad) echo '{"hookSpecificOutput": {decision allow';;
  *:sleep*) sleep "${MODE#sleep}";;
esac
echo "$(date +%s.%N) $EVT end mode=$MODE" >> "$SPIKE_DIR/out/log.txt"
