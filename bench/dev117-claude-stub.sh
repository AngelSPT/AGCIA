#!/usr/bin/env bash
# Story 117 (cierre v1.7): sustituto de `claude` para las mediciones NFR (el usuario prohibe lanzar sesiones reales: consumen su cuota).
# Imita un TUI ocioso de Claude Code: modos de terminal que activa el real (pegado entre corchetes, informes de foco),
# un marco con el prompt vacio y despues no hace nada (solo duerme; sin temporizadores de pantalla). Acepta y muestra los
# argumentos (`--continue`). `dev117-run.ps1` lo instala como /tmp/agm-d117/bin/claude y el estado de prueba lo lanza con
# `env PATH=/tmp/agm-d117/bin:$PATH claude`; el proceso se llama `claude` (comm), asi que `mvp.ps1` lo cuenta como tal.
printf '\033[?2004h\033[?1004h\033[?25l'
printf '\033[38;5;173m* Claude Code (sustituto de bench) %s\033[0m\n' "$*"
printf ' cwd: %s\n\n' "$PWD"
printf '\033[2m+-----------------------------------------------------------+\033[0m\n'
printf '\033[2m|\033[0m > \033[7m \033[0m                                                       \033[2m|\033[0m\n'
printf '\033[2m+-----------------------------------------------------------+\033[0m\n'
printf '\033[2m  ? for shortcuts\033[0m\n'
trap 'exit 0' TERM INT HUP
while :; do sleep 3600 & wait $!; done
