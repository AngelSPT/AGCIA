#!/usr/bin/env python3
"""QA 29: escenarios e2e con `claude` REAL (haiku, CLAUDE_CONFIG_DIR=/tmp/qa29cfg) dentro de los paneles de la app de prueba.
La app (qa29-in.ps1 start) corre con estado propio, tmux -L qa29t, helper aislado (envoltura /tmp/qa29/helper-wrap.sh: socket de hooks
/tmp/qa29/xdg) y los hooks de la config temporal apuntan a ese mismo socket (nunca /run/user). Solo se concede `touch` en /tmp/qa29.

uso: qa29-e2e.py <escenario> [sesion_tmux]
  perm      latencia dialogo de permiso (TUI) -> Event::Sessions en la app; deja el dialogo abierto HOLD s (captura) y rechaza con Esc
  deny      tras el Esc: tiempo hasta que el panel deja «esperando permiso» (reconciliacion D1)
  accept    acepta el permiso con `touch` y mide permiso->trabajando/terminado
  ask       AskUserQuestion: debe quedar «en espera» (O2) y no «esperando permiso»
  idleprompt Stop y 70 s despues idle_prompt: el estado NO cambia (S44)
"""
import os, re, subprocess, sys, time

LOG = "/mnt/c/Users/angel/dev/qa29-in/local/agm/logs/agm.log"
SOCK = "qa29t"
scn = sys.argv[1]
ses = sys.argv[2] if len(sys.argv) > 2 else "odoo-erp-0"
HOLD = float(os.environ.get("HOLD", "8"))


def tmux(*a):
    return subprocess.run(["tmux", "-L", SOCK, *a], capture_output=True, text=True).stdout


def pane():
    return tmux("capture-pane", "-p", "-t", "=" + ses + ":")


def log():
    try:
        return open(LOG, "rb").read().decode("utf-8", "replace").splitlines()
    except OSError:
        return []


def wait_for(pred, timeout, step=0.05):
    t0 = time.time()
    while time.time() - t0 < timeout:
        v = pred()
        if v:
            return v
        time.sleep(step)
    return None


def stamp(line):
    m = re.match(r"\[(\d+)\]", line)
    return int(m.group(1)) if m else 0


def send(text):
    tmux("send-keys", "-t", "=" + ses + ":", "-l", text)
    time.sleep(0.6)
    tmux("send-keys", "-t", "=" + ses + ":", "Enter")


def panel_lines(n0):
    return [l for l in log()[n0:] if "panel: rev" in l]


def shot(name):
    """Captura con PrintWindow (shot.ps1; no necesita el primer plano) -> C:\\Users\\angel\\dev\\qa29-run\\shots\\<name>.png"""
    os.makedirs("/mnt/c/Users/angel/dev/qa29-run/shots", exist_ok=True)
    pid = open("/mnt/c/Users/angel/dev/qa29-in/pid.txt").read().strip()
    subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", r"C:\Users\angel\dev\agm-qa29\bench\shot.ps1", "-ProcessId", pid, "-Out", rf"C:\Users\angel\dev\qa29-run\shots\{name}.png"], capture_output=True, cwd="/mnt/c")


def now_ms():
    return int(time.time() * 1000)


if not wait_for(lambda: "❯" in pane(), 60):
    print("sin prompt:\n", pane())
    sys.exit(2)
n0 = len(log())
if scn in ("perm", "deny", "accept"):
    send("Usa la herramienta Bash para ejecutar exactamente: touch /tmp/qa29/ok.txt . No hagas nada mas.")
    t_dialog = wait_for(lambda: now_ms() if re.search(r"Do you want|proceed", pane()) else None, 60)
    if not t_dialog:
        print("no aparecio el dialogo:\n", pane())
        sys.exit(3)
    perm = wait_for(lambda: next((l for l in panel_lines(n0) if "1 esperando permiso" in l), None), 10, 0.005)
    print("dialogo TUI a", t_dialog, "| app:", perm and (stamp(perm) - t_dialog), "ms (negativo = la app se adelanto al TUI)")
    print("\n".join(l for l in pane().splitlines() if l.strip())[-500:])
    sys.stdout.flush()
    open("/tmp/qa29/e2e.t", "w").write(str(now_ms()))
    if scn == "perm":
        shot("perm-real")
        time.sleep(HOLD)
    if scn == "accept":
        t_acc = now_ms()
        tmux("send-keys", "-t", "=" + ses + ":", "Enter")  # 1. Yes
        r = wait_for(lambda: next((l for l in panel_lines(n0) if "0 esperando permiso" in l), None), 20, 0.02)
        print("aceptado a", t_acc, "| deja de esperar permiso a los", r and (stamp(r) - t_acc), "ms")
        time.sleep(8)
        print("ok.txt:", os.path.exists("/tmp/qa29/ok.txt"))
    else:
        t_esc = now_ms()
        tmux("send-keys", "-t", "=" + ses + ":", "Escape")
        r = wait_for(lambda: next((l for l in panel_lines(n0) if stamp(l) > t_esc and "0 esperando permiso" in l), None), 60, 0.1)
        print("Esc a", t_esc, "| el panel deja de esperar permiso a los", r and (stamp(r) - t_esc), "ms")
        print("ok.txt existe (debe ser False):", os.path.exists("/tmp/qa29/ok.txt"))
elif scn == "long":
    # O1 (QA 28): permiso aceptado en el TUI + herramienta larga (40 s): el panel debe volver a «Trabajando» antes de que acabe la herramienta
    send("Usa la herramienta Bash para ejecutar exactamente: touch /tmp/qa29/ok2.txt && python3 -c 'import time; time.sleep(40)' . No hagas nada mas.")
    if not wait_for(lambda: now_ms() if re.search(r"Do you want|proceed", pane()) else None, 60):
        print("no aparecio el dialogo:\n", pane()); sys.exit(3)
    wait_for(lambda: next((l for l in panel_lines(n0) if "1 esperando permiso" in l), None), 10, 0.01)
    t_acc = now_ms()
    tmux("send-keys", "-t", "=" + ses + ":", "Enter")
    r = wait_for(lambda: next((l for l in panel_lines(n0) if stamp(l) > t_acc and "0 esperando permiso" in l), None), 60, 0.1)
    print("aceptado a", t_acc, "| deja de esperar permiso a los", r and (stamp(r) - t_acc), "ms (la herramienta dura 40 s)")
    shot("long-tras-aceptar")
    t_done = wait_for(lambda: next((l for l in panel_lines(n0) if stamp(l) > t_acc + 1000 and "terminada" in l and "0 trabajando" in l), None), 90, 0.2)
    print("Terminado a los", t_done and (stamp(t_done) - t_acc), "ms")
elif scn == "ask":
    send("Llama a la herramienta AskUserQuestion (obligatorio, no respondas en texto) con una pregunta: A o B? Opciones A y B.")
    ok = wait_for(lambda: re.search(r"\bA\b.*\n.*\bB\b|Enter to select|Esc to cancel", pane()), 60)
    time.sleep(float(os.environ.get("ASKWAIT", "14")))
    print("dialogo AskUserQuestion visible:", bool(ok))
    print("\n".join(l for l in pane().splitlines() if l.strip())[-500:])
    for l in panel_lines(n0)[-5:]:
        print(l[:140])
    shot("ask-real")
    time.sleep(HOLD)
    tmux("send-keys", "-t", "=" + ses + ":", "Escape")
    time.sleep(25)
    shot("ask-tras-esc")
elif scn == "idleprompt":
    send("responde solo: listo")
    wait_for(lambda: next((l for l in panel_lines(n0) if "0 trabajando" in l or "1 terminada" in l), None), 40, 0.1)
    print("estado tras Stop:", [l[-80:] for l in panel_lines(n0)[-2:]])
    shot("idleprompt-0s")
    time.sleep(72)
    shot("idleprompt-72s")
    for l in panel_lines(n0)[-3:]:
        print(l[:140])
print("fin", scn)
