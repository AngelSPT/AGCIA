#!/usr/bin/env python3
"""QA 31: escenarios con `claude` REAL (haiku, CLAUDE_CONFIG_DIR=/tmp/qa31/cfg) en los paneles de una instancia AISLADA de agcia
(bench/qa31-app.ps1 start: estado propio, tmux -L qa31t, helper aislado /tmp/qa31/helper-wrap.sh). No inyecta entrada de Windows.
uso: qa31-e2e.py <escenario> <sesion_tmux> [segundos_de_espera_sin_toast]
  perm   pide un permiso Bash (touch) y mide dialogo(TUI) -> linea `toast:` del log -> historial de Windows (toast aceptado)
  ask    AskUserQuestion (Espera)
  esc    tras perm: Esc y /exit-less; deja el TUI listo
"""
import os, re, subprocess, sys, time

LOG = "/mnt/c/Users/angel/dev/qa31-in/local/agm/logs/agm.log"
SOCK = "qa31t"
scn, ses = sys.argv[1], sys.argv[2]
NOWAIT = float(sys.argv[3]) if len(sys.argv) > 3 else 0  # >0: se espera que NO haya toast durante estos segundos
cwd = "/tmp/qa31/" + ("p1" if ses.startswith("q31p1") else "p2")


def tmux(*a):
    return subprocess.run(["tmux", "-L", SOCK, *a], capture_output=True, text=True).stdout


def pane():
    return tmux("capture-pane", "-p", "-t", "=" + ses + ":")


def log():
    try:
        return open(LOG, "rb").read().decode("utf-8", "replace").splitlines()
    except OSError:
        return []


def wait_for(pred, timeout, step=0.03):
    t0 = time.time()
    while time.time() - t0 < timeout:
        v = pred()
        if v:
            return v
        time.sleep(step)
    return None


def ms():
    return int(time.time() * 1000)


hw = subprocess.Popen(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", r"C:\Users\angel\dev\qa31\bench\qa31-histwatch.ps1", "-Secs", "90"],
                      stdout=subprocess.PIPE, text=True, bufsize=1)
hist = []
import threading
threading.Thread(target=lambda: [hist.append(l.strip()) for l in hw.stdout], daemon=True).start()
time.sleep(2.5)
base = len(hist)
if not wait_for(lambda: "❯" in pane() or "> " in pane(), 60):
    print("claude no llego al prompt:\n", pane()); sys.exit(2)
time.sleep(1.0)
n0 = len(log())
if scn == "perm":
    prompt = f"Usa la herramienta Bash para ejecutar exactamente: touch {cwd}/ok.txt . No hagas nada mas."
    pat = lambda: re.search(r"Do you want|proceed|Yes|permission", pane()) and "touch" in pane()
else:
    prompt = "Usa la herramienta AskUserQuestion para preguntarme si prefiero A o B, con esas dos opciones. No hagas nada mas."
    pat = lambda: re.search(r"Enter to select|Esc to cancel|\bB\b.*\n", pane()) and "A" in pane() and re.search(r"Enter to select|↑/↓|to navigate", pane())
tmux("send-keys", "-t", "=" + ses + ":", prompt)
time.sleep(0.8)
tmux("send-keys", "-t", "=" + ses + ":", "Enter")
t_dialog = wait_for(lambda: ms() if pat() else None, 90, 0.03)
if not t_dialog:
    print("no aparecio el dialogo:\n", pane()); sys.exit(3)
if NOWAIT:
    time.sleep(NOWAIT)
else:
    wait_for(lambda: any("toast:" in l and "activado" not in l for l in log()[n0:]) and len(hist) > base, 15, 0.02)
new = [l for l in log()[n0:] if "toast:" in l]
print(f"t_dialogo={t_dialog}")
for l in new:
    m = re.match(r"\[(\d+)\]", l)
    print(f"LOG  {l[:140]}" + (f"   (+{int(m.group(1)) - t_dialog} ms desde el dialogo)" if m else ""))
for h in hist:
    t, n = h.split()
    print(f"HIST {h}   (+{int(t) - t_dialog} ms desde el dialogo)")
print("toasts nuevos en el log:", len([l for l in new if 'activado' not in l]), " historial inicial/final:", hist[:1], hist[-1:])
print("--- panel TUI ---"); print("\n".join(l for l in pane().splitlines() if l.strip())[-500:])
sys.stdout.flush()
hold = float(os.environ.get("HOLD", "3"))
time.sleep(hold)
hw.kill()
