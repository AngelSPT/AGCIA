import subprocess, struct, os, sys, tempfile, shutil
xdg = tempfile.mkdtemp(prefix="agm-iso-qa46-")
def fr(ty, id, payload): return struct.pack("<BII", ty, id, len(payload)) + payload
def rd(p):
    h = p.stdout.read(9)
    if len(h) < 9: return None
    ty, id, n = struct.unpack("<BII", h)
    return ty, id, p.stdout.read(n)
p = subprocess.Popen([sys.argv[1], "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, "XDG_RUNTIME_DIR": xdg, "AGM_NO_CLAUDE_VERSION": "1"})
p.stdin.write(fr(0x08, 1, b"{}")); p.stdin.flush()
print("hello", rd(p))
p.stdin.write(fr(0x0E, 2, b'{"op":"touch","dst":"/tmp/qa46-viejo-no-debe-existir","root":"/tmp"}')); p.stdin.write(fr(0x0F, 3, b'{"id":2}')); p.stdin.write(fr(0x08, 4, b"{}")); p.stdin.flush()
r = rd(p)
print("tras FS_OP/FS_CANCEL a helper viejo, siguiente trama:", hex(r[0]), r[1], r[2][:100])
print("creado?", os.path.exists("/tmp/qa46-viejo-no-debe-existir"))
p.stdin.close(); p.wait(5)
shutil.rmtree(xdg, ignore_errors=True)
