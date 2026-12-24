#!/usr/bin/env python3
"""203. Cliente P-256 y Desktop JSONL de laboratorio. Solo tráfico en loopback."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

from check_remote_contract import ROOT, digest, enc, require
from check_remote_desktop import CLIENT_IP, HOST, ORIGIN, JsonLines, ProxyConnection, decode

ALGORITHM = ec.ECDSA(hashes.SHA256())
SCOPE = dict(files=True, open=True, screen=True, input=True)


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def raw(value):
    return base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))


def point(key):
    return key.public_key().public_bytes(serialization.Encoding.X962,
                                         serialization.PublicFormat.UncompressedPoint)


def message(path, fields):
    return f"AGCIA-WORKSPACE-2\nPOST\n{path}\n".encode() + compact(fields)


def http(port, path, data=None, expected=200, host=HOST):
    conn = ProxyConnection(port)
    try:
        conn.request("GET" if data is None else "POST", path,
                     None if data is None else compact(data),
                     {**({"Host": host} if host != HOST else {}), "Content-Type": "application/json", "Connection": "close"})
        response = conn.getresponse()
        require(response.status == expected, f"{path} HTTP {response.status}, se esperaba {expected}")
        require(response.getheader("Cache-Control") == "no-store", "Respuesta cacheable")
        require(response.headers.get_all("Content-Type") == ["application/json"], "Tipo HTTP inesperado")
        payload = response.read(409601)
        require(len(payload) <= 409600, "Respuesta incompatible con el límite de Android")
        return json.loads(payload)
    finally:
        conn.close()


@contextmanager
def desktop(binary, home, permissions=SCOPE):
    with subprocess.Popen([binary, "--remote"], env={"HOME": str(home)},
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        try:
            stream = JsonLines(proc)
            stream.send(dict(project="", origin=ORIGIN, ips=[CLIENT_IP], submit=False,
                             decide=False, workspace=dict(peer="peer203", permissions=permissions)))
            port = stream.event("ready")["port"]
            http(port, "/v1/capabilities", expected=503)
            http(port, "/v1/capabilities", expected=403, host="no-valido.invalid")
            http(port, "/v2/challenge", expected=503)
            stream.send({"cmd": "resume"})
            yield stream, port, stream.event("workspace_state")
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=4)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
            require(proc.returncode == 0, "El helper no cerró limpiamente")


class Client:
    def __init__(self):
        self.private = ec.generate_private_key(ec.SECP256R1())
        self.key = enc(point(self.private))
        self.vector = {}

    def sign(self, path, fields):
        msg = message(path, fields)
        signature = enc(self.private.sign(msg, ALGORITHM))
        self.vector[path] = dict(fields=fields, signed_bytes=enc(msg), signature=signature)
        return signature

    def check(self, path, fields, response):
        sig = response["signature"]
        server = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), raw(self.server))
        server.verify(raw(sig), message(path, fields), ALGORITHM)
        self.vector[path] = dict(fields=fields, signed_bytes=enc(message(path, fields)), signature=sig)

    def enroll(self, stream, port, state, scope):
        require(not state["device"] and not state["connected"], "Alta previa inesperada")
        stream.send({"cmd": "invite"})
        qr = decode(stream.event("invitation")["rows"])
        require(set(qr) == {"v", "origin", "path", "server_key", "server", "invitation",
                            "expires_ms", "permissions"}, "Campos QR incompatibles")
        require(len(raw(qr["invitation"])) == 32, "Invitación incorrecta")
        self.server = qr["server_key"]
        require(qr["origin"] == ORIGIN and qr["path"] == "/v2" and qr["v"] == 2, "Destino QR")
        require(qr["server"] == state["server"] == digest(raw(self.server)), "Huella QR")
        require(0 < qr["expires_ms"] - time.time() * 1000 <= 60000, "Vencimiento QR")
        require(qr["permissions"] == scope, "Permisos QR")
        self.scope = scope
        self.bits = "".join("1" if scope[k] else "0" for k in ("files", "open", "screen", "input"))
        phone = "Teléfono de prueba"
        fields = [ORIGIN, self.server, qr["invitation"], self.key, phone, self.bits]
        body = dict(invitation=qr["invitation"], key=self.key, device=phone,
                    signature=self.sign("/v2/enroll", fields))
        http(port, "/v2/enroll", dict(body, device="otro"), 403)
        response = http(port, "/v2/enroll", body, 202)
        require(len(raw(response["id"])) == 32, "ID de alta incorrecto")
        self.enrollment = response["id"]
        event = stream.event("pending")
        require(event["id"] == response["id"] and event["device"] == digest(raw(self.key))
                and event["permissions"] == self.bits, "Consentimiento inconsistente")
        http(port, "/v2/enroll", body, 403)
        http(port, "/v2/challenge", expected=403)
        stream.send(dict(cmd="approve", id=event["id"]))
        stream.event("approved")
        registered = stream.event("workspace_state")
        require(not registered["connected"] and registered["device"] == event["device"], "Alta")
        self.vector.update(qr=qr, mobile_key=self.key)

    def connect(self, stream, port):
        challenge = http(port, "/v2/challenge")
        require(challenge["permissions"] == self.scope and challenge["seconds"] == 30
                and challenge["server_key"] == self.server and len(raw(challenge["id"])) == 32
                and challenge["id"] != self.enrollment, "Desafío incompatible con la inscripción")
        fields = [ORIGIN, self.server, self.key, challenge["id"], self.bits]
        self.check("/v2/challenge", fields, challenge)
        body = dict(id=challenge["id"], signature=self.sign("/v2/session", fields))
        response = http(port, "/v2/session", body)
        require(response["permissions"] == self.scope and len(raw(response["session"])) == 32,
                "Sesión incompatible con la inscripción")
        self.session = response["session"]
        self.check("/v2/consent", fields[:-1] + [self.session, self.bits], response)
        require(stream.event("workspace_state")["connected"], "No conectado")
        http(port, "/v2/session", body, 403)

    def envelope(self, request):
        payload = enc(compact(request))
        nonce = enc(secrets.token_bytes(32))
        fields = [ORIGIN, self.session, nonce, payload]
        return dict(session=self.session, nonce=nonce, request=payload,
                    signature=self.sign("/v2/rpc", fields))

    def rpc(self, stream, port, request, response):
        body = self.envelope(request)
        with ThreadPoolExecutor(1) as worker:
            pending = worker.submit(http, port, "/v2/rpc", body)
            if request["op"] in ("terminal.input", "project.open"):
                check = stream.event("workspace_check")
                stream.send(dict(cmd="workspace_validate", id=check["id"]))
            ev = stream.event("workspace_request")
            require(ev["request"] == request and ev["expires_ms"] > time.time()*1000, "IPC")
            stream.send(dict(cmd="workspace_reply", id="obsoleto", response={"ok": False}))
            stream.send(dict(cmd="workspace_reply", id=ev["id"], response=response))
            require(pending.result() == response, "Respuesta incorrecta")
        http(port, "/v2/rpc", body, 409)


def operations(client, stream, port):
    # Respuestas de la interfaz simulada con los campos que exige WorkspaceOps 1.0.0.
    terminal = dict(id="t", name="Codex", kind="codex", focused=True, state="live", agent_state=None)
    project = dict(id="p", name="Prueba", active=True, terminals=[terminal])
    dest = dict(id="d", name="Otro", state="closed", project=None, error=None)
    client.rpc(stream, port, dict(op="projects.list"),
               dict(ok=True, projects=[project], destinations=[dest]))
    client.rpc(stream, port, dict(op="project.open", project="d"), dict(ok=True, state="requested"))
    client.rpc(stream, port, dict(op="files.list", project="p", path=""),
               dict(ok=True, entries=[dict(name="código.txt", kind="file")], cursor=None))
    client.rpc(stream, port, dict(op="files.read", project="p", path="código.txt"),
               dict(ok=True, text="ñ" * 32768))
    client.rpc(stream, port, dict(op="terminal.screen", project="p", terminal="t"),
               dict(ok=True, text="好\n", columns=2, rows=1, lines=[[[0, "好", 0xffffff, 0, 1, 2]]],
                    cursor=dict(row=0, column=0, visible=True), alternate=True, state="live"))
    client.rpc(stream, port, dict(op="terminal.input", project="p", terminal="t", text="á" * 2048),
               dict(ok=True, state="sent"))


def run(binary, home, export):
    client = Client()
    with desktop(binary, home) as (stream, port, state):
        client.enroll(stream, port, state, SCOPE)
        client.connect(stream, port)
        client.rpc(stream, port, {"op": "projects.list"}, dict(ok=True, projects=[], destinations=[]))
        if export:
            export.write_bytes(json.dumps(client.vector, ensure_ascii=False, indent=2).encode()+b"\n")
        old = client.envelope({"op": "projects.list"})
        client.connect(stream, port)
        http(port, "/v2/rpc", old, 403)
        operations(client, stream, port)
        key = dict(op="terminal.input", project="p", terminal="t", key="escape")
        client.rpc(stream, port, key, dict(ok=True, state="sent"))
        # Un control que espera a la interfaz se invalida si hay otra sesión.
        with ThreadPoolExecutor(1) as worker:
            pending = worker.submit(http, port, "/v2/rpc", client.envelope(key), 503)
            old_check = stream.event("workspace_check")
            client.connect(stream, port)
            stream.send(dict(cmd="workspace_validate", id=old_check["id"]))
            pending.result()
        client.rpc(stream, port, {"op": "projects.list"}, dict(ok=True, projects=[], destinations=[]))
    with desktop(binary, home) as (stream, port, state):
        require(state["device"] == digest(raw(client.key)) and not state["connected"], "Persistencia")
        client.connect(stream, port)
        stream.send({"cmd": "revoke"})
        stream.event("revoked")
    limited = dict.fromkeys(SCOPE, False)
    with desktop(binary, home, limited) as (stream, port, state):
        http(port, "/v2/challenge", expected=403)
        client.enroll(stream, port, state, limited)
    with desktop(binary, home, SCOPE) as (stream, port, state):
        require(state["permissions"] == limited, "Se ampliaron los permisos durante el reinicio")
        client.connect(stream, port)
        http(port, "/v2/rpc", client.envelope({"op": "terminal.input"}), 403)
        client.rpc(stream, port, {"op": "projects.list"}, dict(ok=True, projects=[], destinations=[]))
        result = http(port, "/v2/rpc", client.envelope({"op": "device.revoke"}))
        require(result == {"ok": True, "state": "revoked"}, "Baja móvil no confirmada")
        require(not stream.event("workspace_state")["device"], "Baja móvil no reflejada")
        http(port, "/v2/challenge", expected=403)
    with desktop(binary, home, limited) as (stream, port, state):
        client.enroll(stream, port, state, limited)
    subprocess.run([binary, "--forget-workspace"], env={"HOME": str(home)}, check=True, timeout=5)
    with desktop(binary, home) as (_, port, state):
        require(not state["device"], "La baja local no persistió")
        http(port, "/v2/challenge", expected=403)
    print("OK 203 · QR, firmas, permisos, IPC, reconexión, persistencia y revocación local, remota y sin red")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--helper", type=Path, default=ROOT / "target/debug/agm-helper")
    parser.add_argument("--export", type=Path, help="Escribe vectores de laboratorio sin claves privadas")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        run(args.helper.resolve(), home, args.export)
