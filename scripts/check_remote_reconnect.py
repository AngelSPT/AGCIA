#!/usr/bin/env python3
"""Historia 198. Cliente firmado en loopback, Codex sintético y HOME efímero."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from copy import copy
from datetime import datetime, timezone
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time
import uuid

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

from check_remote_actions import SEND, DECIDE
from check_remote_contract import ROOT, SNAP, digest, enc, require
from check_remote_desktop import Api, JsonLines, ORIGIN, CLIENT_IP, decode, isolated_env

PERMS = ["read", SEND, DECIDE]
WATCH = "/v1/watch"
TRUST = "/v1/trust/"


def decode64(value):
    return base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))


def ttl(obj, maximum):
    seconds = (datetime.fromisoformat(obj["expires_at"]) - datetime.now(timezone.utc)).total_seconds()
    require(0 < seconds <= maximum, "Vencimiento incorrecto")


class Mobile(Api):
    def check(self, name, data):
        if name == "Extension":
            require("request_id" in data, "Falta correlación")
        else:
            super().check(name, data)

    def post(self, path, body, nonce=None, expected=200):
        return self.call("POST", path, [expected], "Extension" if expected == 200 else "Error",
                         body, str(uuid.uuid4()), nonce=nonce)

    def enroll(self, enabled=True):
        self.capabilities(enabled, False)
        msg = dict(device_id=self.device, project_id=self.project, permissions=PERMS,
                   share_answer=False, remember_seconds=28800)
        grant = self.post(TRUST + "enroll", msg, expected=200 if enabled else 403)
        if enabled:
            ttl(grant, 28800)
            self.enrollment = grant["enrollment_id"]
            self.pinned = grant["server_public_key"]
            self.check_record()
            self.capabilities(False, True)

    def capabilities(self, enroll, remembered):
        caps = self.call("GET", "/v1/capabilities", [200], "CapabilitiesResponse")["capabilities"]
        for flag, expected in [("trust.enroll", enroll), ("trust.resume", remembered), ("turn.watch", remembered)]:
            require(caps.get(flag, {}).get("supported", False) is expected, "Capacidad incorrecta " + flag)

    def check_record(self):
        remembered = self.stream.event("remembered")
        require(remembered["device"] == digest(self.point) and remembered["permissions"] == ",".join(PERMS)
                and 0 < remembered["seconds"] <= 28800, "Inscripción incorrecta en Desktop")

    def resume(self):
        client = copy(self)
        client.token = ""
        nonce = enc(secrets.token_bytes(16))
        request = dict(enrollment_id=self.enrollment, permissions=PERMS, share_answer=False)
        result = client.post(TRUST + "challenge", request, nonce)
        encoded = result["challenge"]
        server = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), decode64(self.pinned))
        server.verify(decode64(result["signature"]), encoded.encode(), ec.ECDSA(hashes.SHA256()))
        claims = json.loads(decode64(encoded))
        ttl(claims, 60)
        for field, value in dict(request, client_nonce=nonce, server_public_key=self.pinned, origin=ORIGIN,
                                 v=1, purpose="agcia.remote.resume", device_fingerprint=digest(self.point)).items():
            require(claims[field] == value, "Desafío fuera de alcance")
        msg = dict(enrollment_id=self.enrollment, challenge=encoded, proof=self.sign(encoded.encode()))
        def attempt(_):
            return client.call("POST", TRUST + "resume", [200, 410], "Extension", msg, str(uuid.uuid4()))
        with ThreadPoolExecutor(2) as pool:
            outcomes = list(pool.map(attempt, range(2)))
        grant, = [g for g in outcomes if "access_token" in g]
        require(any(g.get("error", {}).get("code") == "request_expired" for g in outcomes), "Reuso de desafío")
        ttl(grant, 300)
        require(grant["granted_permissions"] == PERMS and grant["granted_project_ids"] == [claims["project_id"]],
                "Alcance del acceso nuevo")
        if self.token:
            self.call("GET", SNAP, [401])
        self.project, self.token, self.device = claims["project_id"], grant["access_token"], grant["device_id"]
        self.stream.event("linked")
        session, = self.call("GET", SNAP, [200], "SnapshotResponse")["sessions"]
        require(session["pc_id"] == claims["pc_id"] and session["project_id"] == self.project, "Instancia errónea")
        return session

    def watch(self):
        target = self.instruction("plantilla")["target"]
        reader = copy(self)
        reader.key = ec.generate_private_key(ec.SECP256R1())
        reader.point = reader.key.public_key().public_bytes(serialization.Encoding.X962,
                                                           serialization.PublicFormat.UncompressedPoint)
        nonce = enc(secrets.token_bytes(16))
        msg = dict(target=target, watch_public_key=enc(reader.point),
                   proof=reader.sign(("AGCIA-WATCH-1\n" + nonce).encode()))
        grant = self.post(WATCH, msg, nonce)
        ttl(grant, 7200)
        reader.token = grant["watch_token"]
        require(0 < self.stream.event("watching")["seconds"] <= 7200, "Sin indicador de seguimiento")
        reader.call("GET", SNAP, [401])
        reader.call("GET", "/v1/approvals", [401])
        self.call("GET", WATCH, [401])
        wrong = copy(self)
        wrong.token = reader.token
        wrong.call("GET", WATCH, [401])
        return reader

    def expect_status(self, status):
        result = self.call("GET", WATCH, [200], "Extension")
        require(set(result) == {"status", "request_id"} and result["status"] == status, "Estado o privacidad")


@contextmanager
def lab(binary, root, env, previous=None, peer="android-1", fail=False):
    project = root / "proyecto"
    project.mkdir(exist_ok=True)
    with subprocess.Popen([str(binary), "--remote"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, env=env, bufsize=0) as process:
        stream = JsonLines(process)
        try:
            start = dict(project=str(project), origin=ORIGIN, ips=[CLIENT_IP], submit=True, decide=True)
            if peer:
                start["remember_peer"] = peer
            stream.send(start)
            port = stream.event("ready")["port"]
            if previous is None:
                stream.send({"cmd": "invite"})
                qr = decode(stream.event("invitation")["rows"])
                phone = Mobile(stream, qr["project_id"], port, qr)
                phone.link(True)
            else:
                stream.send({"cmd": "resume"})
                if fail:
                    stream.event("failed")
                    require(process.wait(timeout=5) != 0, "Reactivación indebida")
                    yield None
                    return
                phone = copy(previous)
                phone.token = ""
                phone.stream, phone.port = stream, port
                phone.check_record()
            yield phone
            if process.poll() is None:
                process.stdin.close()
            require(process.wait(timeout=5) == 0, "El servidor no terminó correctamente")
            require(not process.stderr.read(), "Diagnóstico inesperado")
        finally:
            if process.poll() is None:
                process.kill()


def exercise(binary, root, wait):
    env = isolated_env(root / "home")
    with lab(binary, root, env, peer=None) as temporary:
        temporary.enroll(False)
    with lab(binary, root, env) as phone:
        phone.enroll()
        msg = phone.instruction("qa198-largo" if wait else "Petición de prueba")
        phone.send(msg)
        pending = None if wait else phone.approval()
        reader = phone.watch()
        reader.expect_status("working" if wait else "awaiting_permission")
        if wait:
            print("Esperando el vencimiento real del acceso de cinco minutos", flush=True)
            time.sleep(302)
            phone.stream.event("dormant")
            phone.call("GET", SNAP, [401])
            reader.expect_status("working")
        session = phone.resume()
        require(session["session_id"] == msg["target"]["session_id"], "Se perdió el hilo")
        if wait:
            reader.call("DELETE", WATCH, [200], "Extension", idem=str(uuid.uuid4()))
        else:
            path, body, idem = phone.decide(pending, "approve_once")
            phone.call("POST", path, [200], "ApprovalResolveResponse", body, idem)
            phone.receipt(msg["idempotency_key"], "completed")
            reader.expect_status("completed")
        reader.call("GET", WATCH, [401])
    with lab(binary, root, env, phone, peer="otra", fail=True):
        pass
    with lab(binary, root, env, phone) as again:
        again.call("GET", SNAP, [401])
        renewed = again.resume()
        require(renewed["session_id"] != session["session_id"], "Reinicio sin cambiar de instancia")
        again.call("DELETE", "/v1/devices/" + again.device, [200], "DeviceRevokeResponse", idem=str(uuid.uuid4()))
        again.stream.event("revoked")
    with lab(binary, root, env, phone, fail=True):
        pass
    with lab(binary, root, env) as last:
        last.enroll()
        msg = last.instruction("Otro turno")
        last.send(msg)
        pending = last.approval()
        old = last.watch()
        path, body, idem = last.decide(pending, "approve_once")
        old.call("POST", path, [401], "Error", body, idem)
        last.call("POST", path, [200], "ApprovalResolveResponse", body, idem)
        last.receipt(msg["idempotency_key"], "completed")
        last.send(last.instruction("Segundo"))
        old.call("GET", WATCH, [401])
        require(last.stream.event("watching")["seconds"] == 0, "Seguimiento trasladado al turno siguiente")
    subprocess.run([str(binary), "--forget-remote"], env=env, timeout=5, check=True)
    with lab(binary, root, env, last, fail=True):
        pass
    with lab(binary, root, env) as active:
        active.enroll()
        active.stream.send({"cmd": "revoke"})
        active.stream.event("revoked")
    with lab(binary, root, env, active, fail=True):
        pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/agm-helper")
    parser.add_argument("--wait-expiry", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="agcia198-") as tmp:
        exercise(args.binary.resolve(), Path(tmp), args.wait_expiry)
    print("Consentimiento, seguimiento aislado, reconexión, carrera, reinicio, revocación y olvido verificados")
