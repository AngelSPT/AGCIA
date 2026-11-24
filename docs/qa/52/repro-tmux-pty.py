import subprocess, os, time, sys, pty, fcntl, termios, struct, select
D = os.path.dirname(os.path.abspath(__file__))
S = "agmdev52-proto"
conf = sys.argv[1]
mode = sys.argv[2]
def t(*a): return subprocess.run(["tmux", "-L", S, *a], capture_output=True, text=True).stdout
subprocess.run(["tmux", "-L", S, "kill-server"], capture_output=True)
subprocess.run(["tmux", "-L", S, "-f", conf, "new", "-d", "-x", "80", "-y", "24", "-s", "a", "bash --norc"])
m, sl = pty.openpty()
fcntl.ioctl(sl, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
env = dict(os.environ, TERM="xterm-256color")
p = subprocess.Popen(["tmux", "-L", S, "attach", "-t", "=a"], stdin=sl, stdout=sl, stderr=sl, env=env, start_new_session=True)
time.sleep(0.6)
print("clients", t("list-clients", "-F", "#{client_pid} #{client_flags}").strip())
seen=b""
def send(b):
    global seen
    os.write(m, b); time.sleep(0.3)
    while select.select([m], [], [], 0.05)[0]: seen+=os.read(m, 65536)
def ex(n): return os.path.exists(os.path.join(D, n))
for n in ("uno", "dos"):
    try: os.remove(os.path.join(D, n))
    except FileNotFoundError: pass
send(f"echo uno > {D}/uno\r".encode()); print("uno", ex("uno"))
if mode == "wheel":
    send(b"\x1b[<64;5;5M"); send(b"\x1b[<64;5;5M")
    print("pane_in_mode", t("display", "-p", "-t", "=a:", "#{pane_in_mode}").strip())
else:
    send(b"\x1b[<2;5;5M")
    print("flags", t("list-clients", "-F", "#{client_flags}").strip())
send(b"v"); print("paneles tras pulsar v:", t("list-panes","-t","=a:","-F","x").count("x"))
send(f"echo dos > {D}/dos\r".encode()); print("dos (la tecla llega al shell)", ex("dos"))
print("menu visible en la salida del cliente:", b"Horizontal Split" in seen, b"Swap Up" in seen)
os.killpg(p.pid, 9)
subprocess.run(["tmux", "-L", S, "kill-server"])
