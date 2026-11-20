#!/usr/bin/env bash
# Lanza claude interactivo en tmux (socket spike18) con config de prueba aislada.
set -e
S="tmux -L spike18"; D=/tmp/spike18
$S kill-server 2>/dev/null || true
cd $D/proj
$S new-session -d -s t -x 150 -y 45 "env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT -u CLAUDE_CODE_SESSION_ID -u CLAUDE_CODE_CHILD_SESSION -u CLAUDE_CODE_MESSAGING_SOCKET -u CLAUDE_CODE_MESSAGING_TOKEN -u CLAUDE_CODE_SSE_PORT CLAUDE_CONFIG_DIR=$D/home claude --model haiku --permission-mode default"
