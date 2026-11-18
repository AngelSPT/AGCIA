#!/usr/bin/env bash
# Comprobación manual de compatibilidad VT dentro de un terminal del spike (color verdadero, alt-screen, ratón SGR, paste, foco, teclas).
# Uso: dentro del terminal: spike/tauri/checks.sh   (Ctrl+C para salir). Muestra las secuencias recibidas con cat -v; stty sane.
printf '\e[?1049h\e[2J\e[H'                      # pantalla alternativa
printf 'TRUECOLOR: '; for i in $(seq 0 8 255); do printf '\e[48;2;%d;%d;%dm \e[0m' $i $((255-i)) 128; done; echo
printf 'UTF-8/ancho: ñ áé 日本語 😀 👨‍👩‍👧 ✓ │ ─ █\n'
printf 'Negrita \e[1mB\e[0m cursiva \e[3mI\e[0m subrayado \e[4mU\e[0m\n'
printf '\e[?2004h\e[?1004h\e[?1000h\e[?1002h\e[?1006h'   # bracketed paste, foco, ratón SGR (botón/arrastre)
echo 'Pulsa Shift+Enter, Backspace, pega texto, clic/arrastra/rueda, cambia el foco. Esperado: Shift+Enter=^[^M  Backspace=^?'
stty -icanon -echo -icrnl; trap 'stty sane; printf "\e[?2004l\e[?1004l\e[?1000l\e[?1002l\e[?1006l\e[?1049l"; exit' INT TERM
cat -v; stty sane
