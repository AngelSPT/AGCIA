#!/usr/bin/env python3
"""Contrato de acciones de Desktop, con clave de prueba y App Server simulado."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import uuid

from check_remote_contract import AUTH, Client, MOBILE, ROOT, SNAP, digest, enc, require

SEND = "instruction.submit"
DECIDE = "approval.resolve"
PERMISSIONS = ["read", SEND, DECIDE]


def now():
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


class Operator(Client):
    def connect(self, scopes):
        body = dict(device_public_key=enc(self.point), device_label="Cliente sintético",
                    requested_project_ids=[self.project], requested_permissions=scopes)
        start = self.call("POST", AUTH, [201], "PairingCreateResponse", body, "alta")
        pid = start["pairing_id"]
        require(self.line() == "permission=" + ",".join(scopes), "Permisos de consola")
        require(self.pending() == f"pending={pid} fingerprint={digest(self.point)}", "Huella")
        self.command("approve " + pid, "approved")
        confirm = dict(device_public_key=enc(self.point), proof=self.sign(start["challenge"].encode()),
                       permissions_acknowledged=scopes)
        grant = self.call("POST", f"{AUTH}/{pid}/confirm", [200], "PairingConfirmResponse", confirm, "alta2")
        require(grant["granted_permissions"] == scopes, "Permisos distintos")
        self.token = grant["access_token"]
        self.device = grant["device_id"]
        caps = self.call("GET", "/v1/capabilities", [200], "CapabilitiesResponse")["capabilities"]
        for flag, scope in [(SEND, SEND), ("receipt.get", SEND), (DECIDE, DECIDE), ("approval.list", DECIDE)]:
            require(bool(caps.get(flag, {}).get("supported")) == (scope in scopes), "Capacidad inesperada")

    def instruction(self, text):
        session, = self.call("GET", SNAP, [200], "SnapshotResponse")["sessions"]
        target = {k: session[k] for k in self.schemas["Target"]["required"]}
        msg = dict(target=target, text=text, confirmed_at=now(), idempotency_key=str(uuid.uuid4()))
        self.check("InstructionSubmitRequest", msg)
        return msg

    def send(self, msg, **kw):
        path = f"/v1/sessions/{msg['target']['session_id']}/instructions"
        return self.call("POST", path, [202], "InstructionSubmitResponse", msg, msg["idempotency_key"], **kw)

    def receipt(self, key, status):
        for _ in range(20):
            receipt = self.call("GET", "/v1/receipts/" + key, [200], "ReceiptResponse")["receipt"]
            require(receipt["receipt_id"] == key, "ID de recibo")
            if receipt["status"] == status:
                return
            time.sleep(0.03)
        raise RuntimeError("Falta estado " + status)

    def approval(self):
        for _ in range(20):
            items = self.call("GET", "/v1/approvals?limit=1", [200], "ApprovalPageResponse")["items"]
            if items:
                item, = items
                require(item["command"] == "echo PRIVADO", "Contenido distinto")
                return item
            time.sleep(0.03)
        raise RuntimeError("Falta aprobación")

    def decide(self, approval, choice, changed=False):
        msg = {k: approval[k] for k in ("provider", "provider_version", "item_id", "thread_id",
                                        "request_id", "target")}
        key = str(uuid.uuid4())
        msg.update(expected_content_hash="a"*64 if changed else approval["content_hash"],
                   decision=choice, idempotency_key=key, confirmed_at=now())
        self.check("ApprovalResolveRequest", msg)
        path = f"/v1/approvals/{approval['approval_id']}/resolve"
        return path, msg, key


@contextmanager
def server(binary, contract, root, scopes, prior=None, *, share_answer=False):
    project = root / "proyecto"
    project.mkdir(exist_ok=True)
    fake = root / "codex"
    shutil.copyfile(Path(__file__).parent / "fixtures/codex_194.py", fake)
    fake.chmod(0o700)
    cmd = [binary, "--project", project, "--codex", fake]
    if share_answer:
        cmd.append("--share-answer")
    with subprocess.Popen(cmd, env={**os.environ, "HOME": str(root)},
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
        try:
            op = Operator(contract, process)
            if prior:
                op.key, op.point = prior.key, prior.point
            op.connect(scopes)
            yield op
            process.stdin.write(b"quit\n")
            process.stdin.flush()
            require(process.wait(timeout=5) == 0, "Fallo al cerrar el servicio")
            errors = process.stderr.read()
            require(b"PRIVADO" not in errors and b"Resultado privado" not in errors
                    and op.token.encode() not in errors, "Datos en stderr")
        finally:
            if process.poll() is None:
                process.kill()


def answer_matches(page, target):
    return (page["target"] == target and all(
        item["turn_id"] == target["turn_id"] and item["generation"] == target["generation"]
        for item in page["items"]))


def check_answer(op, enabled):
    caps = op.call("GET", "/v1/capabilities", [200], "CapabilitiesResponse")
    snapshot = op.call("GET", SNAP, [200], "SnapshotResponse")
    session, = snapshot["sessions"]
    for level in (caps, caps["providers"][0], snapshot["projects"][0], session):
        flag = level["capabilities"].get("history.page", {}).get("supported", False)
        require(flag is enabled, "Capacidad de lectura de respuesta incorrecta")
    path = f"/v1/sessions/{session['session_id']}/history?limit=1"
    if not enabled:
        op.call("GET", path, [403])
        return
    require(not op.call("GET", path, [200], "CodexAnswerPage")["items"], "Texto antes de enviar")
    op.call("GET", path, [401], bad=True)
    op.call("GET", path + "&limit=1", [400])
    op.call("GET", "/v1/sessions/otra/history?limit=1", [409])
    for case, expected in [("uno", "Resultado privado 1"), ("dos", "Resultado privado 2"),
                           ("vacio", None), ("largo", "Z" * 65535)]:
        msg = op.instruction("qa197-" + case)
        op.send(msg)
        op.receipt(msg["idempotency_key"], "completed")
        current, = op.call("GET", SNAP, [200], "SnapshotResponse")["sessions"]
        target = {k: current[k] for k in op.schemas["Target"]["required"]}
        page = op.call("GET", path, [200], "CodexAnswerPage")
        require(current["status"] == "completed" and answer_matches(page, target), "Destino incorrecto")
        require(page["page"] == {"limit": 1, "next_cursor": None}, "Paginación incorrecta")
        if expected is None:
            require(not page["items"], "Se conservó una respuesta anterior")
            continue
        item, = page["items"]
        require(item["text"] == expected and item.get("truncated", False) == (case == "largo"),
                "Texto incorrecto o recorte UTF-8 inválido")
        for field, stale in [("turn_id", msg["target"]["turn_id"]), ("generation", target["generation"] + 1)]:
            require(not answer_matches(dict(page, items=[{**item, field: stale}]), target),
                    "Se admitió un mensaje de otro turno o generación")
    return path


def run(binary, contract, root):
    with server(binary, contract, root, PERMISSIONS) as first:
        msg = first.instruction("PRIVADO")
        key = msg["idempotency_key"]
        first.send(msg, discard=True)
        first.receipt(key, "delivered")
        first.send(msg)
        item = first.approval()
        require("interrumpe" in item["scope"], "Falta aviso de interrupción")
        path, changed, wrong = first.decide(item, "deny", changed=True)
        first.call("POST", path, [409], body=changed, idem=wrong)
        path, decision, idem = first.decide(item, "approve_once")
        for _ in range(2):
            response = first.call("POST", path, [200], "ApprovalResolveResponse", decision, idem)
            require(response["status"] == "approved", "Falta aprobación")
        first.receipt(key, "completed")
        new = first.instruction("Segundo")
        first.send(new)
        second = first.approval()
        require("interrumpe" not in second["scope"], "Se ofreció cancelar en lugar de denegar")

        def race(_):
            route, body, idem = first.decide(second, "deny")
            return first.call("POST", route, [200, 409], "DecisionOrConflict", body, idem)

        first.schemas["DecisionOrConflict"] = {"oneOf": [{"$ref": "#/$defs/ApprovalResolveResponse"},
                                                        {"$ref": "#/$defs/Error"}]}
        with ThreadPoolExecutor(max_workers=2) as pool:
            results = list(pool.map(race, range(2)))
        require(sum(r.get("status") == "denied" for r in results) == 1, "Decisión concurrente")
        first.receipt(new["idempotency_key"], "completed")
    with server(binary, contract, root, PERMISSIONS) as cancel:
        stop = cancel.instruction("Interrumpir")
        cancel.send(stop)
        approval = cancel.approval()
        require("interrumpe" in approval["scope"], "Denegación sin aviso")
        path, decision, idem = cancel.decide(approval, "deny")
        for _ in range(2):
            response = cancel.call("POST", path, [200], "ApprovalResolveResponse", decision, idem)
            require(response["status"] == "denied", "No se denegó el comando")
        cancel.receipt(stop["idempotency_key"], "rejected")
        session, = cancel.call("GET", SNAP, [200], "SnapshotResponse")["sessions"]
        require(session["status"] == "awaiting_input", "Turno bloqueado tras denegar")
        followup = cancel.instruction("Continuar")
        cancel.send(followup)
        path, decision, idem = cancel.decide(cancel.approval(), "approve_once")
        cancel.call("POST", path, [200], "ApprovalResolveResponse", decision, idem)
        cancel.receipt(followup["idempotency_key"], "completed")
    with server(binary, contract, root, ["read", SEND], first) as retry:
        stale = dict(new, target=msg["target"], idempotency_key=str(uuid.uuid4()))
        rejected = retry.call("POST", f"/v1/sessions/{stale['target']['session_id']}/instructions",
                   [409], body=stale, idem=stale["idempotency_key"])
        require(rejected["error"]["code"] == "stale_target", "No se comprobó el destino")
        retry.receipt(key, "completed")
        retry.send(msg)
        retry.call("POST", f"/v1/sessions/{msg['target']['session_id']}/instructions",
                   [409], body=dict(msg, text="Otro"), idem=key)
        retry.call("GET", "/v1/approvals", [403])
        lost = retry.instruction("desconectar")
        retry.send(lost)
        retry.receipt(lost["idempotency_key"], "uncertain")
        retry.command("revoke", "revoked")
        retry.call("GET", "/v1/receipts/" + key, [401])
    with server(binary, contract, root, ["read", SEND]) as other:
        other.call("GET", "/v1/receipts/" + key, [404])
        check_answer(other, False)
    require((root / "events").read_text().splitlines() ==
            ["turn", "accept", "turn", "decline", "turn", "cancel", "turn", "accept", "turn"],
            "Se repitió una acción o se envió una decisión incorrecta")
    with server(binary, contract, root, ["read", SEND], share_answer=True) as reader:
        path = check_answer(reader, True)
        reader.command("revoke", "revoked")
        reader.call("GET", path, [401])
    for path in (root / ".agcia-remote-receipts").glob("*/*"):
        data = path.read_bytes()
        require(b"PRIVADO" not in data and b"Resultado privado" not in data and b"ZZZZZZZZZZ" not in data,
                "Contenido en el diario")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contract", type=Path, default=MOBILE / "docs/contract/contract.json")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/agm-remote")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="qa194-") as tmp:
        run(args.binary, json.loads(args.contract.read_bytes()), Path(tmp))
    print("Correctos los envíos, las respuestas finales, los recibos, las decisiones y la revocación en loopback")
