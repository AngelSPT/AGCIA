#!/usr/bin/env python3
"""Prueba local del canal JSONL de agm-helper --remote, sin Tailscale ni Android."""
import argparse
from datetime import datetime, timezone
import http.client
import json
import os
from pathlib import Path
import re
import select
import shutil
import socket
import subprocess
import tempfile
import time

from PIL import Image
import zxingcpp

from check_remote_contract import AUTH, MOBILE, ROOT, SNAP, digest, enc, require
from check_remote_actions import Operator, SEND, DECIDE, check_answer

ORIGIN = "https://pc-prueba.red-prueba.ts.net"
HOST = "pc-prueba.red-prueba.ts.net"
CLIENT_IP = "100.77.77.77"
LOCAL = "127.0.0.1"


def decode(rows):
    require(rows and all(isinstance(row, str) for row in rows), "QR sin filas")
    require(len({len(row) for row in rows}) == 1, "QR no rectangular")
    require(all(set(row) <= {"0", "1"} for row in rows), "QR contiene módulos inválidos")
    side = len(rows)
    require(29 <= side <= 185 and all(len(row) == side for row in rows), "Tamaño de QR inválido")
    image = Image.new("L", (side, side), 255)
    for y, row in enumerate(rows):
        for x, bit in enumerate(row):
            if bit == "1":
                require(4 <= x < side - 4 and 4 <= y < side - 4, "Falta margen QR")
                image.putpixel((x, y), 0)
    result = zxingcpp.read_barcode(
        image.resize((side * 6, side * 6), Image.Resampling.NEAREST),
        formats=zxingcpp.BarcodeFormat.QRCode,
        try_invert=False,
    )
    require(result is not None and result.valid, "QR ilegible")
    try:
        value = json.loads(result.bytes)
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise RuntimeError("QR no contiene JSON válido") from exc
    require(isinstance(value, dict), "QR no contiene un objeto")
    return value


def check_invite(invite, project_id, seconds):
    required = {"v", "origin", "project_id", "server_fingerprint", "secret", "expires_at"}
    require(set(invite) == required, "Campos QR incorrectos")
    require(type(invite["v"]) is int and invite["v"] == 1, "Versión QR inesperada")
    require(invite["origin"] == ORIGIN, "Origen QR incorrecto")
    require(invite["project_id"] == project_id, "Proyecto QR incorrecto")
    for key in ("server_fingerprint", "secret"):
        require(isinstance(invite[key], str) and re.fullmatch(r"[A-Za-z0-9_-]{43}", invite[key]),
                "Campo opaco QR inválido")
    expiry = datetime.fromisoformat(invite["expires_at"])
    now = datetime.now(timezone.utc)
    remain = (expiry - now).total_seconds()
    require(0 < remain <= seconds + 3, "Vencimiento QR incorrecto")
    return expiry


class JsonLines:
    def __init__(self, process):
        self.process = process
        self.pending = b""

    def read(self, timeout=8):
        deadline = time.monotonic() + timeout
        fd = self.process.stdout.fileno()
        while b"\n" not in self.pending:
            wait = deadline - time.monotonic()
            ready, _, _ = select.select([fd], [], [], max(0, wait))
            require(bool(ready), "Tiempo agotado esperando JSONL")
            chunk = os.read(fd, 8192)
            require(bool(chunk), "EOF inesperado en JSONL")
            self.pending += chunk
        raw, self.pending = self.pending.split(b"\n", 1)
        try:
            event = json.loads(raw)
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            raise RuntimeError("Línea JSONL inválida") from exc
        require(isinstance(event, dict) and isinstance(event.get("event"), str),
                "Evento JSONL inválido")
        return event

    def send(self, value):
        self.process.stdin.write(json.dumps(value, separators=(",", ":")).encode() + b"\n")
        self.process.stdin.flush()

    def event(self, expected):
        event = self.read()
        while event["event"] == "activity" and expected != "activity":
            require(set(event) == {"action", "event"}, "Actividad con datos adicionales")
            event = self.read()
        require(event.get("event") == expected, f"Se esperaba evento {expected}")
        return event


class ProxyConnection(http.client.HTTPConnection):
    def __init__(self, port, client_ip=CLIENT_IP):
        super().__init__(LOCAL, port, timeout=5)
        self.port = port
        self.client_ip = client_ip

    def connect(self):
        self.sock = socket.create_connection((LOCAL, self.port), self.timeout, self.source_address)
        # Destino fijado al listener local: sin relay externo ni red de Tailscale.
        line = f"PROXY TCP4 {self.client_ip} {LOCAL} 45678 {self.port}\r\n".encode("ascii")
        self.sock.sendall(line)


    def putrequest(self, method, url, **kwargs):
        kwargs["skip_host"] = True
        super().putrequest(method, url, **kwargs)
        self.putheader("Host", HOST)


class Api(Operator):
    def __init__(self, stream, project, port, invitation):
        self.stream = stream
        self.props = dict(invitation, url=f"http://{LOCAL}:{port}")
        super().__init__(json.loads((MOBILE / "docs/contract/contract.json").read_bytes()), stream.process)
        require(self.project == project, "Proyecto en QR no coincide")

    def invitation(self):
        return self.props

    def connection(self):
        return ProxyConnection(self.port)

    def link(self, decide):
        scopes = ["read", SEND]
        pairing = dict(device_public_key=enc(self.point), device_label="Cliente sintético",
                       requested_project_ids=[self.project], requested_permissions=scopes)
        if decide:
            scopes.append(DECIDE)
        else:
            self.call("POST", AUTH, [403], body=dict(pairing, requested_permissions=scopes + [DECIDE]), idem="extra")
        self.call("POST", AUTH, [403], body=dict(pairing, requested_project_ids=["ajeno"]), idem="ajeno")
        reply = self.call("POST", AUTH, [201], "PairingCreateResponse", pairing, "alta")
        pending = self.stream.event("pending")
        require(reply["server_fingerprint"] == self.fingerprint, "Huella del servidor")
        require(pending["id"] == reply["pairing_id"] and pending["device"] == digest(self.point),
                "Alta o huella incorrecta")
        require(pending["permissions"] == ",".join(scopes) and 0 < pending["seconds"] <= 60, "Alcance incorrecto")
        self.stream.send({"cmd":"approve", "id":pending["id"]})
        self.stream.event("approved")
        confirm = dict(device_public_key=enc(self.point), proof=self.sign(reply["challenge"].encode()),
                       permissions_acknowledged=scopes)
        path = AUTH + "/" + pending["id"] + "/confirm"
        grant = self.call("POST", path, [200], "PairingConfirmResponse", confirm, "confirmar")
        self.token = grant["access_token"]
        self.device = grant["device_id"]
        require(grant["granted_permissions"] == scopes, "Permisos distintos")
        require(0 < self.stream.event("linked")["seconds"] <= 300, "Duración de vínculo")
        if not decide:
            self.call("GET", "/v1/approvals", [403])
        session, = self.call("GET", SNAP, [200], "SnapshotResponse")["sessions"]
        require(session["project_id"] == self.project, "Proyecto incorrecto")


def preflight(port):
    reject_foreign_client(port)
    for host, code in [(HOST, 503), ("otro.red-prueba.ts.net", 403)]:
        with socket.create_connection((LOCAL, port), timeout=4) as conn:
            conn.sendall((f"PROXY TCP4 {CLIENT_IP} {LOCAL} 45678 {port}\r\n"
                          f"GET /v1/capabilities HTTP/1.1\r\nHost: {host}\r\n\r\n").encode())
            response = http.client.HTTPResponse(conn)
            response.begin()
            require(response.status == code, "Preflight o control de Host incorrecto")


def reject_foreign_client(port):
    request = (f"PROXY TCP4 100.77.77.78 {LOCAL} 45678 {port}\r\n"
               f"GET {SNAP} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\r\n").encode()
    with socket.create_connection((LOCAL, port), timeout=5) as conn:
        conn.settimeout(5)
        conn.sendall(request)
        try:
            response = conn.recv(1)
        except (ConnectionResetError, BrokenPipeError):
            response = b""
    require(response == b"", "El helper respondió a una IP ajena")


def isolated_env(home):
    bin_dir = home / ".local" / "bin"
    bin_dir.mkdir(parents=True)
    shutil.copy2(ROOT / "scripts/fixtures/codex_194.py", bin_dir / "codex")
    os.chmod(bin_dir / "codex", 0o700)
    env = {**os.environ, "HOME": str(home), "PATH": str(bin_dir) + os.pathsep + os.defpath,
           "TMUX_TMPDIR": str(home / "tmux")}
    env.pop("TMUX", None)
    return env


def run(binary, decide):
    with tempfile.TemporaryDirectory(prefix="qa196-remote-") as temp:
        project = Path(temp) / "proyecto-sintetico"
        project.mkdir()
        env = isolated_env(Path(temp) / "home")
        with subprocess.Popen([str(binary), "--remote"], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                              bufsize=0) as process:
            stream = JsonLines(process)
            try:
                stream.send({"project": str(project), "origin": ORIGIN, "ips": [CLIENT_IP],
                             "submit": True, "decide": decide, "share_answer": not decide})
                ready = stream.event("ready")
                port = ready.get("port")
                require(type(port) is int and 0 < port < 65536, "Puerto Ready inválido")
                preflight(port)
                stream.send({"cmd": "invite"})
                invitation = stream.event("invitation")
                project_id = invitation.get("project_id")
                require(isinstance(project_id, str) and project_id, "Falta project_id")
                qr = decode(invitation["rows"])
                require(qr["server_fingerprint"] == invitation["server"], "Huella incorrecta")
                require(0 < invitation["seconds"] <= 60, "Plazo de invitación inválido")
                check_invite(qr, project_id, invitation["seconds"])
                api = Api(stream, project_id, port, qr)
                api.link(decide)
                check_answer(api, not decide)
                if decide:
                    msg = api.instruction("PRIVADO")
                    api.send(msg, discard=True)
                    api.receipt(msg["idempotency_key"], "delivered")
                    api.send(msg)
                    path, body, idem = api.decide(api.approval(), "approve_once")
                    api.call("POST", path, [200], "ApprovalResolveResponse", body, idem)
                    api.receipt(msg["idempotency_key"], "completed")
                    recorded = Path(env["HOME"]) / ".local/bin/events"
                    require(recorded.read_text().splitlines() == ["turn", "accept"], "Ejecución duplicada")
                    api.call("DELETE", "/v1/devices/" + api.device, [200], "DeviceRevokeResponse", idem="baja")
                else:
                    stream.send({"cmd": "revoke"})
                stream.event("revoked")
                require(process.wait(timeout=5) == 0, "El helper no terminó tras revocación")
                errors = process.stderr.read()
                for secret in (b"PRIVADO", b"Resultado privado", api.secret.encode(), api.token.encode(),
                               json.dumps(invitation, separators=(",", ":")).encode()):
                    require(secret not in errors, "stderr filtró datos sensibles")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=3)


def check_eof(binary):
    with tempfile.TemporaryDirectory(prefix="qa196-eof-") as temp:
        project = Path(temp) / "proyecto-sintetico"
        project.mkdir()
        env = isolated_env(Path(temp) / "home")
        with subprocess.Popen([str(binary), "--remote"], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                              bufsize=0) as process:
            stream = JsonLines(process)
            stream.send({"project": str(project), "origin": ORIGIN, "ips": [CLIENT_IP],
                         "submit": True, "decide": False})
            ready = stream.event("ready")
            require(type(ready.get("port")) is int and 0 < ready["port"] < 65536,
                    "Puerto Ready inválido antes de EOF")
            process.stdin.close()
            require(process.wait(timeout=5) == 0, "El helper no cerró tras EOF")
            require(process.stderr.read() == b"", "stderr no vacío tras EOF")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/agm-helper")
    args = parser.parse_args()
    require(args.binary.is_file(), "No existe el binario indicado")
    for decide in (False, True):
        run(args.binary.resolve(), decide)
    check_eof(args.binary.resolve())
    print("JSONL, QR, PROXY TCP4, Host, vínculo, permisos, Codex, recibos, revocación y EOF verificados en loopback")
