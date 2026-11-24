import subprocess, struct, json, os, time, tempfile, sys, shutil
BIN = sys.argv[1]
base = tempfile.mkdtemp(prefix="qa46-stdio-")
xdg = tempfile.mkdtemp(prefix="agm-iso-qa46-")
root = os.path.join(base, "p"); os.makedirs(os.path.join(root, "d"))
open(os.path.join(root, "big"), "wb").write(b"x" * 400_000_000)
HELLO, HELLO_OK, ERR = 0x08, 0x87, 0x8F
def fr(ty, id, payload): return struct.pack("<BII", ty, id, len(payload)) + payload
def rd(p):
    h = p.stdout.read(9)
    if len(h) < 9: return None
    ty, id, n = struct.unpack("<BII", h)
    return ty, id, p.stdout.read(n)
p = subprocess.Popen([BIN, "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, "XDG_RUNTIME_DIR": xdg, "AGM_NO_CLAUDE_VERSION": "1"})
p.stdin.write(fr(HELLO, 1, b"{}")); p.stdin.flush()
print("hello", rd(p))
bad = [b"", b"{", b"null", b"[]", b'{"op":"nope"}', b'{"op":"copy"}', b"\xff\xfe\x00", b'{"op":"copy","root":5}', b'{"op":"copy","root":"/x","src":[null]}',
       b'{"op":"delete","root":"%s","src":["%s"]}' % (root.encode(), root.encode())]
for i, b in enumerate(bad):
    p.stdin.write(fr(0x0E, 100 + i, b)); p.stdin.flush()
    r = rd(p)
    print(i, b[:40], "->", hex(r[0]), r[1], r[2][:110])
p.stdin.write(fr(0x0F, 5, b"basura")); p.stdin.write(fr(0x0F, 6, json.dumps({"id": 9999}).encode())); p.stdin.flush()
p.stdin.write(fr(HELLO, 2, b"{}")); p.stdin.flush()
r = rd(p)
print("helper vivo tras basura:", hex(r[0]), r[1])
print("raiz sigue:", os.path.isdir(root))
cp = json.dumps({"op": "copy", "src": [root + "/big"], "dst": root + "/d", "root": root, "conflict": "fail"}).encode()
p.stdin.write(fr(0x0E, 50, cp)); p.stdin.flush()
time.sleep(0.05)
p.stdin.write(fr(0x0E, 50, cp)); p.stdin.flush()
time.sleep(0.05)
p.stdin.write(fr(HELLO, 3, b"{}")); p.stdin.flush()
t0 = time.time()
while time.time() - t0 < 5:
    r = rd(p)
    if r[0] == ERR: print("id duplicado ->", r[1], r[2][:100])
    if r[0] == HELLO_OK and r[1] == 3: print("hello respondido con copia en curso (%.2fs)" % (time.time() - t0)); break
print("d durante copia:", os.listdir(os.path.join(root, "d")))
p.stdin.close()
t0 = time.time(); p.wait(timeout=10)
print("salida helper en %.2fs rc=%s" % (time.time() - t0, p.returncode))
print("d tras cerrar stdin:", os.listdir(os.path.join(root, "d")))
shutil.rmtree(base, ignore_errors=True); shutil.rmtree(xdg, ignore_errors=True)
