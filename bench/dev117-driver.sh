#!/usr/bin/env bash
# Story 117: encadena las mediciones de dev117-run.ps1 (desde WSL) y deja un log por paso. Uso: dev117-driver.sh <dir-logs> <paso>...
# Pasos: themes nfr idle idletheme latency cat  (cada uno con las rondas de la story 117: themes 3, nfr 3, idle 3, idletheme 1, latency 5, cat 2)
LOG="$1"; shift
mkdir -p "$LOG"
B='C:\Users\angel\AppData\Local\Temp\agm-d117-bench'
ps() { powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$B\\$1" "${@:2}"; }
for s in "$@"; do
  echo "== $s $(date +%T)" >> "$LOG/driver.log"
  case "$s" in
    themes)    ps dev117-run.ps1 -What themes -Rounds 3 > "$LOG/themes.log" 2>&1
               ps dev117-cierre.ps1 -What clean -Dir 'C:\Users\angel\AppData\Local\Temp\agm-d117-mvp' -Socket agm-d117-m >> "$LOG/themes.log" 2>&1 ;;
    nfr)       ps dev117-run.ps1 -What nfr -Rounds 3 > "$LOG/nfr.log" 2>&1 ;;
    idle)      ps dev117-run.ps1 -What idle -Rounds 3 > "$LOG/idle.log" 2>&1 ;;
    idletheme) ps dev117-run.ps1 -What idletheme -Rounds 1 > "$LOG/idletheme.log" 2>&1 ;;
    latency)   ps dev117-run.ps1 -What latency -Rounds 5 > "$LOG/latency.log" 2>&1 ;;
    cat)       ps dev117-run.ps1 -What cat -Rounds 2 > "$LOG/cat.log" 2>&1 ;;
  esac
  echo "== fin $s $(date +%T)" >> "$LOG/driver.log"
done
echo ALLDONE >> "$LOG/driver.log"
