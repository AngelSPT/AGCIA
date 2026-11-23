#!/usr/bin/env python3
"""Story 29: prueba con `claude` REAL (Haiku) sobre config TEMPORAL, con el helper de la app aislado.

Requisitos (los prepara quien lo lanza, ver docs/stories/29): agcia ya abierta con `bench/run29.sh start29 'open:/tmp/dev29/real-p1,panel'`,
`CLAUDE_CONFIG_DIR=/tmp/dev29/cfg` (credenciales enlazadas, confianza SOLO en esa config, hooks de `install-hooks --settings` hacia
/tmp/dev29/agm-helper) y un tmux propio (`-L dev29c`). NO toca ~/.claude.json, ~/.claude/settings.json ni el hook.sock real.

Mide: del momento en que el dialogo de permiso aparece en el TUI (sondeo cada 50 ms) a la linea del log de la app «1 esperando permiso»
(= `Event::Sessions` aplicado en la UI y repintado pedido). Luego captura la ventana y rechaza el permiso con Esc (no se ejecuta nada).
"""
import os, re, subprocess, sys, time

XDG = sys.argv[1]
# tiempo del hook anotado por el settings de prueba en /tmp/dev29/hookts
LOG = "/mnt/c/Users/angel/dev/dev29-in/local/agm/logs/agm.log"
CWD = sys.argv[2] if len(sys.argv) > 2 else "/tmp/dev29/real-p1"
SOCK = "dev29c"
ENV = f"XDG_RUNTIME_DIR={XDG} CLAUDE_CONFIG_DIR=/tmp/dev29/cfg"


def tmux(*a):
    return subprocess.run(["tmux", "-L", SOCK, *a], capture_output=True, text=True).stdout


def pane():
    return tmux("capture-pane", "-p", "-t", "c1")


def log_tail():
    try:
        return open(LOG, "rb").read().decode("utf-8", "replace").splitlines()
    except OSError:
        return []


def wait_for(pred, timeout, step=0.1):
    t0 = time.time()
    while time.time() - t0 < timeout:
        v = pred()
        if v:
            return v
        time.sleep(step)
    return None


subprocess.run(["tmux", "-L", SOCK, "kill-server"], capture_output=True)
tmux("new-session", "-d", "-s", "c1", "-c", CWD, "-x", "150", "-y", "45", f"env {ENV} claude --model haiku --permission-mode default")
if not wait_for(lambda: "❯" in pane() or "> " in pane(), 40):
    print("claude no llego al prompt:\n", pane())
    sys.exit(2)
time.sleep(1.5)
n0 = len(log_tail())
tmux("send-keys", "-t", "c1", "Usa la herramienta Bash para ejecutar exactamente: touch /tmp/dev29/real-p1/ok.txt . No hagas nada mas.")
time.sleep(0.8)
tmux("send-keys", "-t", "c1", "Enter")
t_dialog = wait_for(lambda: time.time() if re.search(r"Do you want|proceed|Yes|permission", pane()) and "touch" in pane() else None, 60, 0.05)
if not t_dialog:
    print("no aparecio el dialogo de permiso:\n", pane())
    subprocess.run(["tmux", "-L", SOCK, "kill-server"], capture_output=True)
    sys.exit(3)
t_dialog_ms = int(t_dialog * 1000)
perm = wait_for(lambda: next((l for l in log_tail()[n0:] if "1 esperando permiso" in l), None), 10, 0.01)
if not perm:
    print("la app no registro el permiso; log:\n", "\n".join(log_tail()[-8:]))
else:
    t_ui = int(re.match(r"\[(\d+)\]", perm).group(1))
    print(f"LATENCIA real: dialogo en el TUI -> app (Event::Sessions aplicado) = {t_ui - t_dialog_ms} ms  ({perm[:90]})")
    try:
        t_hook = int(open("/tmp/dev29/hookts").read().split()[-1])
        print(f"LATENCIA hook: inicio del cliente del hook PermissionRequest -> app = {t_ui - t_hook} ms (el settings de prueba anota `date` justo antes del exec)")
    except (OSError, ValueError, IndexError):
        pass
print("--- panel del TUI ---")
print("\n".join(l for l in pane().splitlines() if l.strip())[-700:])
sys.stdout.flush()
open("/tmp/dev29/real29.t", "w").write(str(int(time.time() * 1000)))
# deja el permiso abierto unos segundos para la captura (la hace quien lanza este script)
time.sleep(float(os.environ.get("HOLD", "6")))
tmux("send-keys", "-t", "c1", "Escape")
time.sleep(1)
tmux("send-keys", "-t", "c1", "/exit", "Enter")
time.sleep(2)
subprocess.run(["tmux", "-L", SOCK, "kill-server"], capture_output=True)
print("ok.txt existe:", os.path.exists("/tmp/dev29/real-p1/ok.txt"))
