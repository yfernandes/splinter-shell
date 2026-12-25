#!/usr/bin/env python3
"""Publishes the 1, 5 and 15 minute load averages as `average`, every `interval` seconds."""

import json
import os
import select
import sys
import time

ID = os.environ["SPP_PLUGIN"]  # "example/load"


def send(type_, **fields):
    print(json.dumps({"v": 1, "type": type_, **fields}, separators=(",", ":")), flush=True)


def publish():
    one, five, fifteen = os.getloadavg()
    send("set", key=f"plugin.{ID}.average", payload={"one": one, "five": five, "fifteen": fifteen})


send("hello", payload={"plugin": ID, "spec": 1})

interval, ready, buffer = 30, False, b""
due = time.monotonic()
while True:
    # Wait for the host, but no longer than the next sample.
    if not select.select([0], [], [], max(0, due - time.monotonic()))[0]:
        publish()
        due = time.monotonic() + interval
        continue
    chunk = os.read(0, 65536)
    if not chunk:
        break  # EOF: the host is gone
    *lines, buffer = (buffer + chunk).split(b"\n")
    for line in lines:
        msg = json.loads(line)
        if msg["type"] == "welcome":
            send("watch", id="config", key=f"plugin.{ID}.config")
        elif msg["type"] == "value":  # the settings, now and whenever they change
            interval = msg["payload"]["interval"]
            publish()
            due = time.monotonic() + interval
            if not ready:
                ready = True
                send("ready")
        elif msg["type"] == "stop":
            sys.exit(0)
