# Write a plugin

A plugin is a program the shell starts and keeps running. It talks to the shell in lines of JSON
on its standard input and output, and in return the shell's TypeScript, its Lua and
`splinter-shell ctl` can read the state it publishes, listen to its events and call its commands.
Use one for anything that needs the operating system and not only the bus: a program to run, a
file to watch, a network to ask.

This page writes one by walking through [`examples/plugins/hello`](../../examples/plugins/hello),
the package that Splinter's own tests run. A test checks that every code block below comes from
those two files. [Plugins](../plugins.md) is the specification this page doesn't repeat: what the
host guarantees, how names map to channels, and the limits. [Extension recipes](extension-recipes.md)
puts plugins to work next to Lua and `ctl`.

## What you need

- A language that can read lines from stdin, write lines to stdout and encode JSON. The example is
  Python 3 and uses nothing but its standard library. There is no Splinter library for plugins and
  no socket to open: even a POSIX `sh` script can do the handshake and publish state with `printf`.
- A running shell and `splinter-shell ctl` to try the plugin. A plugin isn't a client of the bus
  socket (`SPLINTER_SOCKET`, which `ctl` and scripts use) and can't reach other channels. It reads the
  system itself, and the shell reads the plugin.
- Care: a plugin runs with your own authority, and nothing sandboxes it.

## 1. The package

A plugin is a folder with a `plugin.toml` next to the program. The manifest names the plugin, says how
to run it and declares everything it will publish:

```toml plugin.toml
id = "example/hello"
name = "Hello"
version = "1.0.0"
spec = 1
optional = ["system.log@1"]

[service]
runtime = "exec"
entry = "hello.py"

# Public: shells and `splinter-shell ctl` reach these as `ext.<alias>.greeting` (state and
# command) and `ext-event.<alias>.greeted` (transient event).
[[provides]]
capability = "example.hello@1"
visibility = "public"
state = ["greeting"]
events = ["greeted"]
commands = ["greet"]

# Private: only this service can read `visits`. Everything else is denied.
[[provides]]
capability = "example.hello.private@1"
visibility = "private"
state = ["visits"]

[[setting]]
key = "greeting"
type = "string"
default = "hello"
```

- `id` is `<namespace>/<name>` and is the plugin's identity. `entry` is an executable file inside the
  folder, and its executable bit must be set.
- A key that no `[[provides]]` marks `public` is private: only the plugin can see it. Declare what
  other programs may use, and nothing more.
- `[[setting]]` is what users can change. The host checks their values against `type`, `min` and
  `max` before your program sees them.

All the keys are in [config.md](../config.md#plugin-packages).

## 2. Say hello

The program starts in its package folder, with its id in `SPP_PLUGIN`. Its standard output carries
protocol lines and nothing else: print diagnostics to standard error, which the shell writes to its
log, or send them with `system.log.write`. Every line is one JSON object with `v` (always 1) and a
`type`:

```python hello.py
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
```

Keys travel as `plugin.<id>.<name>`: your own scope, which is all you may write. The first message
the program sends is `hello`, which repeats what the package says. The shell checks it against the
package, and rejects it, without a restart, if the id, the spec or the requested capabilities differ:

```python hello.py
send("hello", payload={"plugin": ID, "spec": 1, "requires": [], "optional": ["system.log@1"]})

visits = 0
ready = False
for line in sys.stdin:  # EOF: the host is gone
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    kind = msg.get("type")
```

The shell answers `welcome`: the capabilities it grants (`caps`, only `system.log` exists today), its own
name and version, and the folders that are yours (`context.dirs`: `package`, `data` and `cache`). There
is no other way to learn them. A `reject` instead of the `welcome` carries a `code` and a `message`.

## 3. Settings and `ready`

Settings aren't in `welcome`. They are a key the host owns, `plugin.<id>.config`, with the user's
values on top of your defaults. Watch it. You get its current value at once, and a message with the
same `id` you gave:

```python hello.py
    if kind == "welcome":
        send("handle", key=key("greet"))
        # The setting is the host-owned `config` key. Watching it also reports later changes.
        send("watch", id="config", key=key("config"))

    elif kind == "value" and msg.get("id") == "config":
        # State set before `ready` is held and published at `ready` as one snapshot.
        send("set", key=key("greeting"), payload=(msg.get("payload") or {}).get("greeting", "hello"))
        send("set", key=key("visits"), payload=visits)
        if not ready:
            ready = True
            send("ready")
```

`ready` says that the program has started and found out what is true. Until then the shell reports it as
`starting`, and what it `set` is held back and published together at `ready`, so nobody sees a half
started service. A program that doesn't send `ready` within 30 seconds counts as crashed. `handle` takes
ownership of a command: one handler per key.

Later changes of the setting arrive as `value` messages for the same key but **without** the `id`, so a
program that wants them matches on `key`. This one matches on the `id`, so it reads the setting once,
and a changed `greeting` reaches it when it restarts.

## 4. State, events and commands

A state key keeps its last value: `set` replaces it, `unset` removes it, and everybody watching hears
about a change. An event is told once to whoever listens now, and never kept. A command is a call that
gets exactly one answer, `result` or `error`:

```python hello.py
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
```

Reply to a `call` with the `id` it came with. Setting a value equal to the current one tells nobody.

When the host asks you to stop, clean up and leave. Exiting without being asked is a crash, even with
status 0:

```python hello.py
    elif kind == "stop":
        log(f"stopping: {(msg.get('payload') or {}).get('reason')}")
        break  # exiting after `stop` is a clean stop. The host then reaps the process.
```

## 5. Run it

Point the shell at the folder. A shell author puts the table in `shell.toml`; to try it, any user can
put it in `~/.config/my-shell/config.toml` (`my-shell` is the shell's `app_id`). The table's name,
`hello`, is the alias that names its channels:

```toml
[plugins.hello]
package = "/path/to/splinter/examples/plugins/hello"

[plugins.hello.settings]
greeting = "ahoy"
```

Start the shell, or reload it with `splinter-shell ctl --app-id my-shell reload`, and ask:

```sh
splinter-shell ctl --app-id my-shell get bus.service.hello
splinter-shell ctl --app-id my-shell get ext.hello.greeting
splinter-shell ctl --app-id my-shell cmd ext.hello.greet '{"name":"Ana"}'
splinter-shell ctl --app-id my-shell get ext.hello.greeting
```

The first says `{"present":true,"value":{"since":…,"state":"running"}}`, the second
`{"present":true,"value":"ahoy"}`. The command prints `"hello, Ana!"`, and then the state reads
`{"present":true,"value":"hello, Ana!"}`. State arrives wrapped, as `{"present":true,"value":…}`, or
`{"present":false}` for a key with no value: **absent means unknown**, never empty or zero. In a second
terminal, `sub` shows what happens while you call it again:

```sh
splinter-shell ctl --app-id my-shell sub 'ext-event.hello.*'
```

```text
{"channel":"ext-event.hello.greeted","payload":{"name":"Bo"}}
```

Events have a root of their own, `ext-event`, so `ext.hello.*` matches state only. Try
`get ext.hello.visits`: it is private, and the answer is `unknown_channel`, the same as for a key that
doesn't exist. The same plugin reaches a shell's TypeScript as `plugin(ipc, "hello")`
([SDK](../sdk.md#typescript-sdk)) and Lua as `subscribe("ext.hello.greeting", …)`.

## 6. When something goes wrong

`ctl` shows the caller's side of an `error` like this:

| You send, as `code` | The caller sees |
| --- | --- |
| `invalid` | `invalid_payload: invalid: expected {name}` |
| `not_found`, `unavailable` | `handler_not_registered: not_found: …` |
| `denied`, `timeout`, `conflict`, `internal`, anything else | `internal: denied: …` |

Try it with `cmd ext.hello.greet '{}'`. The codes are the specification's ([Errors](../reference/spp/draft-1.2.md#errors)),
and your own text is in the message. Everything the host doesn't like in a message of yours comes back
as an `error` with the `id` you sent, or without one for a line that isn't JSON: writing outside your
scope is `denied`, a second `handle` on a key is `conflict`, an unknown `type` is `invalid`. A command
nobody answers within 30 seconds fails as `timeout`, and `ctl` itself gives up after 5. While the
plugin isn't running its commands don't exist: `unknown_command`.

## 7. Crashes, restarts and stopping

Watch the plugin's availability in one terminal, and in another find the process and kill it:

```sh
splinter-shell ctl --app-id my-shell sub 'bus.service.*'
```

```sh
kill -9 "$(pgrep -f hello.py)"
```

`bus.service.hello` goes from `running` to `crashed`, with a `reason`, then to `starting` and `running`
again, about a second later. The `reason` is `exit` for any exit you didn't ask for, `start_timeout` for no
`ready` in time, and `overloaded` for a program that doesn't read what is sent to it. Restarts wait
1, 2, 4, 8, 16 and then 30 seconds for as long as it keeps failing, and start over once a run lasted 30
seconds past `ready`. What the program published is gone with the process: **each start begins empty**,
so `ext.hello.greeting` reads `{"present":false}` until the new one is `ready`. Watchers stay
subscribed. What is kept across a restart: the settings.

A `reject` isn't retried: the plugin stays `stopped` until a reload sees a different `plugin.toml` or
`[plugins.hello]` table. The same compare decides what a reload does: new settings go to the running
program, a changed package restarts it, and an edited `hello.py` alone isn't noticed, so **bump
`version`** when you change the program.

To stop a plugin the shell sends `stop` with a reason (`disable`, `reload` or `shutdown`), waits 3
seconds, sends TERM, waits 2 more and sends KILL. It also kills what is left of the plugin's process
group. A helper that has to outlive it must leave the group (`setsid`).

## 8. Limits

| What | Limit |
| --- | --- |
| One line | 16 MiB of UTF-8 |
| Messages waiting for the program | 1024 or 32 MiB; past that it is `overloaded` |
| Time from start to `ready` | 30 seconds |
| A command's answer | 30 seconds, or the caller's own `timeout_ms` |
| Events waiting for a listener | 1024 per client; the oldest go, and `bus.dropped {"count":n}` says how many |
| Standard error | rate limited, and the log says how many lines it left out |
| Capabilities | `system.log@1` only. A package that requires another is rejected |

State, commands and replies are never dropped. A program that writes faster than the host reads is held
back by its pipe, so it is slow and nobody else is. The rest of the numbers, and why, are in
[Plugins](../plugins.md#supervision).

## Where next

Copy `examples/plugins/hello` and change the names. [Extension recipes](extension-recipes.md) has a
plugin that publishes on a timer, one that runs a program on command, and the Lua and key binds that
use them. [Plugins](../plugins.md) is the specification, and the
[draft it implements](../reference/spp/draft-1.2.md) says what the protocol allows beyond the part
Splinter hosts today.
