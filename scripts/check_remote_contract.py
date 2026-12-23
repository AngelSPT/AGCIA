#!/usr/bin/env python3
"""Verificación de la CLI WSL frente al JSON Schema de Mobile, sin teléfono ni red externa."""
import argparse
import base64
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import select
import subprocess
import tempfile
import time
from urllib.parse import urlsplit
import uuid

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from jsonschema import Draft202012Validator, FormatChecker
from referencing import Registry

ROOT = Path(__file__).resolve().parents[1]
MOBILE = ROOT.parent / "agcia-android-remote"
AUTH = "/v1/pairings"
SNAP = "/v1/snapshot"
OPERATIONS = {
    "pairing.create": ("POST", AUTH, 201, "PairingCreateRequest", "PairingCreateResponse"),
    "pairing.confirm": ("POST", AUTH + "/{pairing_id}/confirm", 200,
                        "PairingConfirmRequest", "PairingConfirmResponse"),
    "auth.revoke_device": ("DELETE", "/v1/devices/{device_id}", 200, None, "DeviceRevokeResponse"),
    "capabilities.list": ("GET", "/v1/capabilities", 200, None, "CapabilitiesResponse"),
    "snapshot.get": ("GET", SNAP, 200, None, "SnapshotResponse"),
}


def require(ok, msg):
    if not ok:
        raise RuntimeError(msg)


def enc(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def digest(data):
    return enc(hashlib.sha256(data).digest())


class Console:
    def __init__(self, reader, writer):
        self.reader = reader
        self.writer = writer
        self.lines = b""

    def line(self):
        deadline = time.monotonic() + 8
        fd = self.reader.fileno()
        while b"\n" not in self.lines:
            ready, _, _ = select.select([fd], [], [], max(0, deadline - time.monotonic()))
            require(ready, "Tiempo agotado esperando la consola local")
            data = os.read(fd, 8192)
            require(data, "Cierre inesperado de la consola local")
            self.lines += data
        line, self.lines = self.lines.split(b"\n", 1)
        return line.decode().rstrip("\r")

    def command(self, line, expected):
        self.writer.write((line + "\n").encode())
        self.writer.flush()
        require(self.line() == expected, "El operador no obtuvo el acuse esperado")


class Client(Console):
    def __init__(self, contract, process, console=None):
        super().__init__(console or process.stdout, console or process.stdin)
        self.schemas = contract["$defs"]
        self.key = ec.generate_private_key(ec.SECP256R1())
        self.point = self.key.public_key().public_bytes(
            serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
        self.token = ""
        props = self.invitation()
        url = urlsplit(props["url"])
        require(url.hostname == "127.0.0.1" and url.port, "Debe escuchar en loopback")
        self.port = url.port
        self.secret = props["secret"]
        self.project = props["project_id"]
        self.fingerprint = props.get("server_fingerprint")

    def invitation(self):
        props = {}
        for _ in range(3):
            name, value = self.line().split("=", 1)
            props[name] = value
        return props

    def connection(self):
        return http.client.HTTPConnection("127.0.0.1", self.port, timeout=8)

    def pending(self):
        return self.line()

    def check(self, name, data):
        schema = {"$ref": "#/$defs/" + name, "$defs": self.schemas}
        validator = Draft202012Validator(schema, format_checker=FormatChecker(), registry=Registry())
        err = next(validator.iter_errors(data), None)
        if err:
            raise RuntimeError(f"Contrato {name}, campo {err.json_path}, regla {err.validator}")

    def sign(self, data):
        return enc(self.key.sign(data, ec.ECDSA(hashes.SHA256())))

    def call(self, method, path, expected, schema="Error", body=None, idem="", nonce=None, bad=False, discard=False):
        req_id = str(uuid.uuid4())
        nonce = nonce or enc(secrets.token_bytes(16))
        data = json.dumps(body, separators=(",", ":")).encode() if body is not None else b""
        confirm = method == "POST" and path.startswith(AUTH + "/") and path.endswith("/confirm")
        cred = self.secret if path == AUTH else ("" if confirm else self.token)
        headers = {"X-Request-Id": req_id, "X-AGCIA-Nonce": nonce}
        if idem:
            headers["Idempotency-Key"] = idem
        if method == "POST":
            headers["Content-Type"] = "application/json"
        if path == AUTH:
            headers["X-AGCIA-Pairing-Secret"] = self.secret
        elif cred:
            headers["Authorization"] = f"Bearer {cred}"
        lines = ["AGCIA-1", method, path, req_id, idem, nonce, digest(data), digest(cred.encode())]
        signed = "\n".join(lines).encode()
        headers["X-AGCIA-Signature"] = self.sign(signed + (b"X" if bad else b""))
        conn = self.connection()
        try:
            conn.request(method, path, data, headers)
            resp = conn.getresponse()
            if discard:
                return
            raw = resp.read()
            require(resp.status in expected, f"{method} {schema} devolvió HTTP {resp.status}")
            require(resp.getheader("Cache-Control") == "no-store", "Falta no-store")
            if resp.status == 429:
                require(1 <= int(resp.getheader("Retry-After", "0")) <= 60, "Plazo incorrecto")
        finally:
            conn.close()
        obj = json.loads(raw)
        self.check(schema, obj)
        require(obj["request_id"] == req_id, "Correlación incorrecta")
        return obj

    def pair(self):
        key = enc(self.point)
        body = dict(device_public_key=key, device_label="Prueba de contrato",
                    requested_project_ids=[self.project], requested_permissions=["read"])
        self.check("PairingCreateRequest", body)
        self.call("POST", AUTH, [401, 403], body=body, idem="alterada", bad=True)
        self.call("POST", AUTH, [403], body=dict(body, requested_project_ids=["otro"]), idem="ajeno")
        start = self.call("POST", AUTH, [201], "PairingCreateResponse", body, "alta")
        if self.fingerprint is not None:
            require(start["server_fingerprint"] == self.fingerprint, "Instancia inesperada")
        pid = start["pairing_id"]
        require(self.pending() == f"pending={pid} fingerprint={digest(self.point)}",
                "La huella local no coincide con la clave")
        replay = self.call("POST", AUTH, [201], "PairingCreateResponse", body, "alta")
        require(replay["challenge"] == start["challenge"], "Se duplicó el desafío")
        self.call("POST", AUTH, [409], body=dict(body, device_label="otro"), idem="alta")
        path = f"{AUTH}/{pid}/confirm"
        confirm = dict(device_public_key=key, proof=self.sign(start["challenge"].encode()),
                       permissions_acknowledged=["read"])
        self.check("PairingConfirmRequest", confirm)
        self.call("POST", path, [403], body=confirm, idem="confirmar")
        self.command("approve " + pid, "approved")
        grant = self.call("POST", path, [200], "PairingConfirmResponse", confirm, "confirmar")
        require(grant["granted_permissions"] == ["read"] and
                grant["granted_project_ids"] == [self.project], "Permisos imprevistos")
        self.token = grant["access_token"]
        self.device = grant["device_id"]

    def snapshot(self, count):
        data = self.call("GET", SNAP, [200], "SnapshotResponse")
        require([item["project_id"] for item in data["projects"]] == [self.project],
                "La instantánea filtró otro proyecto")
        require(len(data["sessions"]) == count, "Recuento incorrecto de sesiones autorizadas")
        require(all(s["project_id"] == self.project and s["status"] == "unknown"
                    for s in data["sessions"]), "Estado o autorización incorrectos")
        require("PRIVADO" not in json.dumps(data), "Se expuso información local")
        return {s["session_id"] for s in data["sessions"]}


def run(binary, contract, base):
    for capability, expected in OPERATIONS.items():
        entries = [op for op in contract["operations"] if op["capability"] == capability]
        require(len(entries) == 1, f"Revisar declaración de {capability} en Mobile")
        op = entries[0]
        actual = (op["method"], contract["api_base_path"] + op["path"], op["status"],
                  op["request"], op["response"])
        require(actual == expected, f"Mobile cambió el contrato de {capability}")

    # Un servidor distinto por ensayo. No abrir ni leer el socket de AGCIA del usuario.
    sock = "qa191-" + uuid.uuid4().hex[:12]
    root = base / "Proyecto PRIVADO $ A"
    root.mkdir()
    env = {**os.environ, "TMUX_TMPDIR": str(base)}
    env.pop("TMUX", None)

    def tmux(*args):
        subprocess.run(["tmux", "-L", sock, "-f", "/dev/null", *args], env=env,
                       capture_output=True, check=True, timeout=5)

    def session(name, path):
        tmux("new-session", "-d", "-s", name, "/bin/sleep 180")
        tmux("set-option", "-t", name, "@agm_cwd", "hex:" + str(path).encode().hex())

    try:
        session("PRIVADO-2", root / "sub")
        previous = None
        for local in [False, True]:
            with subprocess.Popen([binary, "--project", root, "--socket", sock, "--port", "0"],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as process:
                try:
                    client = Client(contract, process)
                    if previous:
                        require(previous.secret != client.secret and previous.project != client.project,
                                "El reinicio reutilizó los datos de alta")
                        previous.port = client.port
                        previous.call("GET", SNAP, [401])
                    client.pair()
                    caps = client.call("GET", "/v1/capabilities", [200], "CapabilitiesResponse")
                    supported = {k for k, v in caps["capabilities"].items() if v["supported"]}
                    require(supported == set(OPERATIONS), "Capacidades incorrectas")
                    client.snapshot(0)
                    session("PRIVADO-1", root)
                    require(client.snapshot(1) == client.snapshot(1), "Cambió el ID de la sesión")
                    tmux("kill-session", "-t", "PRIVADO-1")
                    client.snapshot(0)
                    nonce = enc(secrets.token_bytes(16))
                    client.call("GET", SNAP, [200], "SnapshotResponse", nonce=nonce)
                    client.call("GET", SNAP, [401, 403, 409], nonce=nonce)
                    client.call("GET", SNAP, [401, 403], bad=True)
                    client.call("POST", "/v1/sessions/prueba/instructions", [422], body={}, idem="cerrada")
                    if local:
                        tmux("kill-server")
                        client.call("GET", SNAP, [503])
                        client.command("revoke", "revoked")
                    else:
                        path = "/v1/devices/" + client.device
                        for _ in range(2):
                            client.call("DELETE", path, [200], "DeviceRevokeResponse", idem="baja")
                        client.call("DELETE", path, [429], idem="baja")
                    client.call("GET", SNAP, [401, 403])
                    process.stdin.write(b"quit\n")
                    process.stdin.flush()
                    require(process.wait(timeout=6) == 0, "Error al cerrar el servicio")
                    previous = client
                finally:
                    if process.poll() is None:
                        process.kill()
    finally:
        subprocess.run(["tmux", "-L", sock, "kill-server"], env=env,
                       capture_output=True, timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contract", type=Path, default=MOBILE / "docs/contract/contract.json")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/agm-remote")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="qa191-") as tmp:
        run(args.binary, json.loads(args.contract.read_bytes()), Path(tmp))
    print("Contrato Mobile verificado en loopback con revocación local y remota")
