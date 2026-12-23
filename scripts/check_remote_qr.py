#!/usr/bin/env python3
"""Prueba del QR de Desktop con PTY, un certificado de ensayo y tmux en loopback."""
import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import http.client
import json
import os
from pathlib import Path
import pty
import re
import select
import socket
import socketserver
import ssl
import subprocess
import tempfile
import termios
import threading
import uuid

from PIL import Image
import zxingcpp

from check_remote_contract import AUTH, Client, MOBILE, OPERATIONS, ROOT, SNAP, enc, require

HOST = "pc-prueba.red-prueba.ts.net"
ORIGIN = "https://" + HOST
LOCAL = "127.0.0.1"
ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")


def decode(rows):
    # Reconstruir los píxeles de la terminal, sin consultar los datos del generador.
    require(rows and len({len(row) for row in rows}) == 1, "QR incompleto")
    image = Image.new("L", (len(rows[0]), 2 * len(rows)), 255)
    for y, row in enumerate(rows):
        for x, char in enumerate(row):
            require(char in " ▀▄█", "Módulo desconocido")
            if char in "▀█":
                image.putpixel((x, 2 * y), 0)
            if char in "▄█":
                image.putpixel((x, 2 * y + 1), 0)
    result = zxingcpp.read_barcode(image.resize((image.width * 6, image.height * 6),
                                               Image.Resampling.NEAREST),
                                   formats=zxingcpp.BarcodeFormat.QRCode, try_invert=False)
    require(result and result.valid, "QR ilegible")
    return json.loads(result.bytes)


def validate(invite, expected, now):
    require(set(invite) == {"v", "origin", "project_id", "server_fingerprint", "secret", "expires_at"},
            "Campos de la invitación incorrectos")
    require(type(invite["v"]) is int and invite["v"] == 1, "Versión inesperada")
    require(invite["origin"] == expected, "Origen inesperado")
    for name in ("secret", "project_id", "server_fingerprint"):
        require(re.fullmatch(r"[A-Za-z0-9_-]{43}", invite[name]), "Identificador inválido")
    expires = datetime.fromisoformat(invite["expires_at"])
    require(0 < (expires - now).total_seconds() <= 60, "Vencimiento inválido")


def rejects(action, reason):
    try:
        action()
    except RuntimeError as exc:
        if str(exc) != reason:
            raise
    else:
        raise RuntimeError("No se rechazó el caso de prueba")


class QrClient(Client):
    def line(self):
        return ANSI.sub("", super().line())

    def invitation(self):
        fields = {}
        while (line := self.line()) != "qr_begin":
            name, value = line.split("=", 1)
            require(name in {"url", "origin", "project_id", "server_fingerprint", "expires_at"},
                    "Dato inesperado en la consola")
            fields[name] = value
        rows = []
        while (line := self.line()) != "qr_end":
            rows.append(line)
        require("origen" in self.line(), "Falta la indicación de verificar el destino")
        invite = decode(rows)
        validate(invite, ORIGIN, datetime.now(timezone.utc))
        for name in ("origin", "project_id", "server_fingerprint", "expires_at"):
            require(fields[name] == invite[name], "QR distinto de la consola")
        rejects(lambda: validate(invite, "https://otro.red-prueba.ts.net", datetime.now(timezone.utc)),
                "Origen inesperado")
        rejects(lambda: validate(invite, ORIGIN, datetime.fromisoformat(invite["expires_at"])),
                "Vencimiento inválido")
        return {**invite, "url": fields["url"]}

    def connection(self, host=HOST):
        # Se sustituye solo la resolución. El nombre de TLS, el SNI y Host siguen intactos.
        conn = http.client.HTTPSConnection(host, context=self.context, timeout=5)
        conn._create_connection = lambda *_: socket.create_connection((LOCAL, self.tls_port), 5)
        return conn

    def pending(self):
        require(self.line() == "origin=" + ORIGIN, "Origen ausente al aprobar")
        require(self.line() == "project_id=" + self.project, "Proyecto ausente al aprobar")
        require(self.line() == "server_fingerprint=" + self.fingerprint, "Huella ausente al aprobar")
        require(self.line() == "permission=read", "Permiso ausente al aprobar")
        require("approve ID" in self.line(), "Falta la indicación para aprobar")
        return self.line()


class Relay(socketserver.BaseRequestHandler):
    """Transporta bytes sin reescribir cabeceras ni registrar solicitudes."""

    def handle(self):
        self.request.settimeout(5)
        try:
            with self.server.context.wrap_socket(self.request, server_side=True) as tls, \
                    socket.create_connection((LOCAL, self.server.backend), 5) as backend:
                while True:
                    ready = [tls] if tls.pending() else select.select([backend, tls], [], [], 5)[0]
                    if not ready:
                        return
                    for src in ready:
                        chunk = src.recv(16384)
                        if not chunk:
                            return
                        (backend if src is tls else tls).sendall(chunk)
        except ssl.SSLError:
            # La prueba de nombre incorrecto interrumpe el saludo antes del primer HTTP.
            return


@contextmanager
def proxy(client, folder):
    cert, key = folder / "test.crt", folder / "test.key"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-nodes", "-days", "1", "-subj", "/CN=" + HOST, "-addext", "subjectAltName=DNS:" + HOST,
                    "-keyout", key, "-out", cert], check=True, capture_output=True, timeout=8)
    client.context = ssl.create_default_context(cafile=str(cert))
    with socketserver.TCPServer((LOCAL, 0), Relay) as server:
        server.backend = client.port
        server.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        server.context.load_cert_chain(cert, key)
        client.tls_port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            yield
        finally:
            server.shutdown()
            thread.join()


def exercise(client, scenario):
    if scenario == "expiry":
        require(select.select([client.reader], [], [], 65)[0], "La consola no ocultó el QR")
        require(client.line() == "expired", "Falta el aviso de vencimiento")
        body = dict(device_public_key=enc(client.point), device_label="Prueba de vencimiento",
                    requested_project_ids=[client.project], requested_permissions=["read"])
        client.call("POST", AUTH, [410], body=body, idem="alta")
        return
    wrong = client.connection("otro.red-prueba.ts.net")
    try:
        wrong.connect()
        raise RuntimeError("Se aceptó un certificado de otro nombre")
    except ssl.SSLCertVerificationError:
        pass
    finally:
        wrong.close()
    conn = client.connection()
    try:
        conn.request("GET", SNAP, headers={"Host": "otro.red-prueba.ts.net", "X-Forwarded-Host": HOST})
        response = conn.getresponse()
        require(response.status == 403 and response.getheader("Cache-Control") == "no-store",
                "Host incorrecto aceptado")
        response.read()
    finally:
        conn.close()
    if scenario == "mismatch":
        client.fingerprint = "A" * 43
        rejects(client.pair, "Instancia inesperada")
        return
    client.pair()
    caps = client.call("GET", "/v1/capabilities", [200], "CapabilitiesResponse")
    require(set(caps["capabilities"]) == set(OPERATIONS), "Capacidades inesperadas")
    client.snapshot(1)
    client.call("DELETE", "/v1/devices/" + client.device, [200], "DeviceRevokeResponse", idem="baja")
    client.call("GET", SNAP, [401])


def run(binary, contract, folder, wait_expiry):
    sock = "qa192-" + uuid.uuid4().hex[:12]
    env = {**os.environ, "TMUX_TMPDIR": str(folder)}
    env.pop("TMUX", None)
    tmux = ["tmux", "-L", sock, "-f", "/dev/null"]
    args = [binary, "--origin", ORIGIN, "--project", folder, "--socket", sock]
    denied = subprocess.run(args, input=b"", env=env, capture_output=True, timeout=5)
    require(denied.returncode != 0 and not denied.stdout and b"secret=" not in denied.stderr,
            "Se permitió redirigir el QR")
    try:
        subprocess.run([*tmux, "new-session", "-d", "-s", "ensayo", "/bin/sleep 90"],
                       env=env, check=True, capture_output=True, timeout=5)
        subprocess.run([*tmux, "set-option", "-t", "ensayo", "@agm_cwd", folder],
                       env=env, check=True, capture_output=True, timeout=5)
        scenarios = ["mismatch", "success"]
        if wait_expiry:
            scenarios.append("expiry")
        for scenario in scenarios:
            master, slave = pty.openpty()
            with os.fdopen(master, "r+b", buffering=0) as console, os.fdopen(slave, "wb") as tty:
                termios.tcsetwinsize(slave, (60, 120))
                attrs = termios.tcgetattr(slave)
                attrs[3] &= ~termios.ECHO
                termios.tcsetattr(slave, termios.TCSANOW, attrs)
                with subprocess.Popen(args, stdin=tty, stdout=tty, stderr=subprocess.PIPE, env=env) as process:
                    try:
                        client = QrClient(contract, process, console=console)
                        with proxy(client, folder):
                            exercise(client, scenario)
                        console.write(b"quit\n")
                        require(process.wait(timeout=5) == 0, "Cierre de prueba incompleto")
                        errors = process.stderr.read()
                        require(client.secret.encode() not in errors and b"qr_begin" not in errors,
                                "Datos de alta en los diagnósticos")
                    finally:
                        if process.poll() is None:
                            process.kill()
    finally:
        subprocess.run([*tmux, "kill-server"], env=env, capture_output=True, timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contract", type=Path, default=MOBILE / "docs/contract/contract.json")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/agm-remote")
    parser.add_argument("--wait-expiry", action="store_true", help="Esperar además el plazo real de 60 s")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="qa192-") as tmp:
        run(args.binary, json.loads(args.contract.read_bytes()), Path(tmp), args.wait_expiry)
    print("QR de consola, origen, certificado, consentimiento y cinco operaciones HTTPS verificados en loopback")
