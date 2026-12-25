#!/usr/bin/env python3
"""A minimal Splinter plugin: Shell Plugin Protocol over stdin and stdout, standard library only.

stdout carries protocol lines and nothing else. Diagnostics go to stderr, or to the host's log
with `system.log.write`.
"""

import json
import os
import sys

ID = os.environ["SPP_PLUGIN"]  # "example/hello"


def send(type_, **fields):
    print(json.dumps({"v": 1, "type": type_, **fields}, separators=(",", ":")), flush=True)


def key(local):
    return f"plugin.{ID}.{local}"


def log(msg, level="info"):
    send("call", id="log", key="system.log.write", payload={"level": level, "msg": msg})


send("hello", payload={"plugin": ID, "spec": 1, "requires": [], "optional": ["system.log@1"]})

visits = 0
ready = False
for line in sys.stdin:  # EOF: the host is gone
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    kind = msg.get("type")

    if kind == "welcome":
        send("handle", key=key("greet"))
        # The setting is the host-owned `config` key. Watching it also reports later changes, which
        # come without this id.
        send("watch", id="config", key=key("config"))

    elif kind == "value" and msg.get("key") == key("config"):
        # State set before `ready` is held and published at `ready` as one snapshot.
        send("set", key=key("greeting"), payload=(msg.get("payload") or {}).get("greeting", "hello"))
        send("set", key=key("visits"), payload=visits)
        if not ready:
            ready = True
            send("ready")

    elif kind == "call" and msg.get("key") == key("greet"):
        name = (msg.get("payload") or {}).get("name")
        if not isinstance(name, str) or not name:
            send("error", id=msg["id"], payload={"code": "invalid", "message": "expected {name}"})
            continue
        visits += 1
        greeting = f"hello, {name}!"
        send("set", key=key("greeting"), payload=greeting)
        send("set", key=key("visits"), payload=visits)
        send("emit", key=key("greeted"), payload={"name": name})  # not retained, not replayed
        send("result", id=msg["id"], payload=greeting)

    elif kind == "stop":
        log(f"stopping: {(msg.get('payload') or {}).get('reason')}")
        break  # exiting after `stop` is a clean stop. The host then reaps the process.
