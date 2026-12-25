#!/usr/bin/env python3
"""Handles `send`: shows a desktop notification with notify-send."""

import json
import os
import subprocess
import sys

ID = os.environ["SPP_PLUGIN"]  # "example/notify"


def send(type_, **fields):
    print(json.dumps({"v": 1, "type": type_, **fields}, separators=(",", ":")), flush=True)


send("hello", payload={"plugin": ID, "spec": 1})

for line in sys.stdin:
    msg = json.loads(line)
    if msg["type"] == "welcome":
        send("handle", key=f"plugin.{ID}.send")
        send("ready")
    elif msg["type"] == "call":
        args = msg.get("payload") or {}
        summary, body = args.get("summary"), args.get("body", "")
        if not isinstance(summary, str) or not summary or not isinstance(body, str):
            send("error", id=msg["id"], payload={"code": "invalid", "message": "expected {summary, body?}"})
            continue
        try:
            done = subprocess.run(["notify-send", "--", summary, body], capture_output=True, timeout=5)
        except (OSError, subprocess.TimeoutExpired) as err:
            send("error", id=msg["id"], payload={"code": "unavailable", "message": f"notify-send: {err}"})
            continue
        if done.returncode == 0:
            send("result", id=msg["id"], payload={"ok": True})
        else:
            send("error", id=msg["id"], payload={"code": "internal", "message": done.stderr.decode(errors="replace")[:200]})
    elif msg["type"] == "stop":
        break
