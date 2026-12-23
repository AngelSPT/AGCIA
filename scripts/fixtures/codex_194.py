#!/usr/bin/python3 -I
"""Doble local de la parte de Codex App Server usada en la historia 194."""
import json
from pathlib import Path
import sys
import time


def emit(**payload):
    print(json.dumps(payload), flush=True)


def record(event):
    with (Path(__file__).parent / "events").open("a") as f:
        print(event, file=f)


def run():
    if sys.argv[1:] == ["--version"]:
        print("codex-cli 0.180.0")
        return
    assert sys.argv[1:] == ["app-server"]
    thread = "thread-1"
    number = 0
    for line in sys.stdin:
        frame = json.loads(line)
        method = frame.get("method")
        params = frame.get("params")
        if method == "initialize":
            emit(id=frame["id"], result={"userAgent": "codex-cli/0.180.0"})
        elif method == "initialized":
            continue
        elif method == "thread/start":
            cwd = str(Path.cwd())
            assert params["cwd"] == cwd and params["ephemeral"]
            assert params["sandbox"] == "read-only" and params["approvalPolicy"] == "on-request"
            emit(id=frame["id"], result={
                "cwd": cwd, "approvalPolicy": "on-request", "approvalsReviewer": "user",
                "sandbox": {"type": "readOnly", "networkAccess": False},
                "thread": {"id": thread, "cwd": cwd, "ephemeral": True, "cliVersion": "0.180.0"},
            })
        elif method == "turn/start":
            assert params["threadId"] == thread
            text, = params["input"]
            assert text["type"] == "text"
            record("turn")
            if text["text"] == "desconectar":
                return
            number += 1
            rpc = 81 if number == 1 else "r-2"
            turn = {"id": f"turn-{number}", "status": "inProgress"}
            emit(id=frame["id"], result={"turn": turn})
            emit(method="turn/started", params={"threadId": thread, "turn": turn})
            if text["text"] == "qa198-largo":
                continue
            if text["text"].startswith("qa197-"):
                dest = {"threadId": thread, "turnId": turn["id"]}
                emit(method="item/agentMessage/delta", params={**dest, "delta": "PARCIAL"})
                item = {"id": f"msg-{number}", "type": "agentMessage", "phase": "final_answer"}
                emit(method="item/completed", params={**dest, "item": dict(item, phase="commentary", text="INTERMEDIO")})
                if text["text"] != "qa197-vacio":
                    answer = "Z" * 65535 + "ñ" if text["text"] == "qa197-largo" else f"Resultado privado {number}"
                    emit(method="item/completed", params={**dest, "item": dict(item, text=answer)})
                for wrong in ({"threadId": "otro"}, {"turnId": f"turn-{number - 1}"}):
                    emit(method="item/completed", params={**dest, **wrong, "item": dict(item, text="AJENO")})
                turn["status"] = "completed"
                emit(method="turn/completed", params={"threadId": thread, "turn": turn})
                continue
            # Codex 0.180.0 puede ofrecer cancel como única forma de denegar.
            amendment = ["echo", "PRIVADO"]
            choices = ["accept", {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": amendment}}, "cancel"]
            if text["text"] == "Segundo":
                choices.append("decline")
            emit(id=rpc, method="item/commandExecution/requestApproval", params={
                "threadId": thread, "turnId": turn["id"], "itemId": f"item-{number}",
                "cwd": cwd, "command": "echo PRIVADO", "reason": "Ejemplo",
                "environmentId": "local", "availableDecisions": choices,
                "commandActions": [], "proposedExecpolicyAmendment": amendment,
                "kind": "command", "startedAtMs": int(time.time() * 1000),
            })
        else:
            assert method is None and frame["id"] == rpc
            decision = frame["result"]["decision"]
            assert decision in ("accept", "decline", "cancel") and decision in choices
            record(decision)
            emit(method="serverRequest/resolved", params={"threadId": thread, "requestId": rpc})
            turn["status"] = "interrupted" if decision == "cancel" else "completed"
            emit(method="turn/completed", params={"threadId": thread, "turn": turn})


if __name__ == "__main__":
    run()
