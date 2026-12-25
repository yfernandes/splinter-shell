# Extension recipes

Three ways to extend a running shell without touching its TypeScript, and a fourth recipe that
puts them together:

| Surface | Where the code runs | Use it for |
| --- | --- | --- |
| **Lua** (`shell.lua`) | Inside the shell, on its own thread | React to events, call commands, glue |
| **Plugin** | A program of its own | New data, long-running work, anything that needs the operating system |
| **`splinter-shell ctl`** | A one-shot client | Scripts, terminals and compositor key binds |

Each recipe is self-contained and copy-pasteable, and every command on this page was run. The files
are in [`extension-recipes/`](extension-recipes/), and a test checks that the code blocks below come
from them. The recipes assume a shell whose `app_id` is `my-shell`, so the files below live in
`~/.config/my-shell/`. After changing one of them, `splinter-shell ctl --app-id my-shell reload` applies it.

## Which surface?

| I want to… | Use |
| --- | --- |
| Compute config with variables or conditionals | Lua, see [config.md](../config.md#lua-layers) |
| React to an event and call a command | Lua `subscribe` and `command` (recipe 1) |
| Publish something the shell can't read itself (a file, a program, a service) | A plugin (recipe 2) |
| Run a program for the shell | A plugin with a command (recipe 3) |
| Start an action from a key bind or a script, or read state in a terminal | `ctl` (recipe 4) |
| Add a subsystem that needs the daemon's own access (D-Bus, PipeWire, Wayland) | A service in the core, not an extension |

They combine. A plugin publishes, Lua reacts to what it published, and a key bind starts the whole
chain.

## Recipe 1: React to an event (Lua)

`subscribe` runs a function when a channel publishes, and at once with the value it has now.
`command` calls a channel's command and waits for the reply. This one turns a `focus_mode` flag on
while workspace 9 is active, and off when you leave:

```lua lua/focus-mode.lua
-- Workspace 9 is for focus: turn the shell's focus mode on there, and off again when you leave.
subscribe("hyprland.active_workspace", function(workspace)
  command("ui.set", { key = "focus_mode", value = workspace.id == 9 })
end)
```

Save it as `~/.config/my-shell/shell.lua` and reload. Then change workspace and read the flag, which
is what a bar's TypeScript would show:

```sh
splinter-shell ctl --app-id my-shell reload
splinter-shell ctl --app-id my-shell get ui.focus_mode
hyprctl dispatch 'hl.dsp.focus({ workspace = 9 })'
splinter-shell ctl --app-id my-shell get ui.focus_mode
```

The flag is `false`, then `true`. `ui.*` is state that any client may write, see
[recipe 4](#recipe-4-start-the-shells-logic-from-outside). The file may also `return { ... }` config
like any layer, but it doesn't have to: one with only hooks is fine.

- The value is the channel's payload as a table, with the field names you get from
  `splinter-shell ctl get hyprland.active_workspace`: `id`, `name`, `monitor`. `null` becomes `nil`.
- A prefix subscribes to every channel under it: `subscribe("hyprland.*", function(value, channel) … end)`.
- `state.get("power.battery")` is the last value, or `nil`. `print` goes to the shell's log. A callback
  that fails is logged with its file and line and stays subscribed.
- Lua may call whatever `ctl` may, except `shell.reload`, `session.unlock`, and every command that takes
  a secret: `auth.*`, `polkit.*` and `greetd.*` are closed to it. The limits (callbacks stop after 1
  second, `command` after 5) are in [SDK → Lua and the bus](../sdk.md#lua-and-the-bus).

## Recipe 2: Publish your own data (plugin)

A shell's TypeScript has no files and no processes. A plugin does, and publishes what it finds as
state. This one publishes the load average every few seconds. The package is a manifest and a program;
[Write a plugin](plugin-protocol.md) explains each line.

```toml load/plugin.toml
id = "example/load"
name = "Load average"
version = "1.0.0"
spec = 1

[service]
runtime = "exec"
entry = "load.py"

# Public: shells, Lua and `splinter-shell ctl` read it as `ext.<alias>.average`.
[[provides]]
capability = "example.load@1"
visibility = "public"
state = ["average"]

[[setting]]
key = "interval"
type = "int"
default = 30
min = 1
max = 3600
```

```python load/load.py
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
```

The shell takes plugins from its config, as tables named by the alias. Put the package folder
anywhere and add this to `~/.config/my-shell/config.toml`. The alias, `load`, names the channel,
`ext.load.average`:

```toml
[plugins.load]
package = "/path/to/splinter/docs/guide/extension-recipes/load"

[plugins.load.settings]
interval = 5
```

```sh
splinter-shell ctl --app-id my-shell reload
splinter-shell ctl --app-id my-shell get ext.load.average
```

```text
{"present":true,"value":{"fifteen":2.86,"five":3.87,"one":4.86}}
```

A change of `interval` in the config reaches the running plugin on the next reload, without a
restart. Read it where you need it, in TypeScript:

```ts
import { ipc, plugin } from "@splinter-shell/sdk";

type Load = { one: number; five: number; fifteen: number };

const load = plugin(ipc, "load");
const stop = load.watch<Load>("average", (value) => {
  if (value === undefined) return; // the plugin isn't running: unknown, not zero
  console.log(value.one);
});
```

`value` is `undefined` while the plugin is down or hasn't started. Don't draw that as zero. Call
`stop()` when the component goes away. In Lua the same state arrives wrapped, as `{ present, value }`:

```lua
subscribe("ext.load.average", function(average)
  if average.present and average.value.one > 4 then
    print("busy: " .. average.value.one)
  end
end)
```

Two limits to know. The plugin samples for as long as it is enabled, whether anybody watches or not,
because plugins get no signal that a watcher came or left ([coverage, Open 8](../coverage.md#open)), so a
shell that doesn't need the data leaves the table out of its config. And the type `Load` is your claim,
since plugins don't describe their payloads yet.

## Recipe 3: Run a program for the shell (plugin command)

A plugin can also answer commands. This one shows a desktop notification with `notify-send`, which a
shell can't start itself. `handle` claims the command, and every call gets one `result` or `error` back:

```toml notify/plugin.toml
id = "example/notify"
name = "Notify"
version = "1.0.0"
spec = 1

[service]
runtime = "exec"
entry = "notify.py"

# Public: anything that reaches the shell's bus may call `ext.<alias>.send`.
[[provides]]
capability = "example.notify@1"
visibility = "public"
commands = ["send"]
```

```python notify/notify.py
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
```

Add `[plugins.notify]` with `package` pointing at the folder, reload, and call it from a terminal.
The reply is what the plugin put in `result`:

```sh
splinter-shell ctl --app-id my-shell cmd ext.notify.send '{"summary":"Hello","body":"from ctl"}'
splinter-shell ctl --app-id my-shell cmd ext.notify.send '{"body":"no summary"}'
```

```text
{"ok":true}
splinter-shell: invalid_payload: invalid: expected {summary, body?}
```

The same command from Lua, which sends a notification when workspace 9 comes up, and from TypeScript:

```lua lua/meeting-notify.lua
-- Say so, through the notify plugin, when workspace 9 comes up.
subscribe("hyprland.active_workspace", function(workspace)
  if workspace.id == 9 then
    command("ext.notify.send", { summary = "In a meeting", body = "Focus mode on." })
  end
end)
```

```ts
import { ipc, plugin } from "@splinter-shell/sdk";

const notify = plugin(ipc, "notify");
await notify.call("send", { summary: "Hello", body: "from the shell" }); // rejects with a PluginError
```

`notify-send` talks to whoever owns `org.freedesktop.Notifications`, which with Splinter running is
the shell's own notification service: the message shows up on `notifications.posted`. A reload
replays the current workspace, so the Lua above sends its notification again if you reload while on
workspace 9. A plugin command exists only while its plugin is running, so a call made in the first moments after the shell
starts, before the plugin is up, fails as `unavailable` (TypeScript) or raises an error naming the
file and line (Lua). The `PluginError`'s `code` is the protocol's, and its `detail` has the plugin's own text.
A plugin that blocks, as `subprocess.run` does here, answers one call at a time. Fine for a
notification; start long work in a thread.

## Recipe 4: Start the shell's logic from outside

Caelestia could be driven from outside with `qs ipc call` handlers (`cycleOutput`, `toggleDnd`) and
with its own shortcuts. Splinter has no channel for a shell's own actions and doesn't grab keys. What it has
is `splinter-shell ctl`, which can call every core command, and `ui.*`, shared state any client may write.
That is enough, with limits described at the end. The moving parts, from the simplest:

**From a terminal or a script.** `get` prints a channel's last value, `sub` one line per change until you stop it, and `cmd`
calls a command. Everything is JSON, so `jq` fits:

```sh
splinter-shell ctl --app-id my-shell get hyprland.active_workspace | jq .id
splinter-shell ctl --app-id my-shell sub 'hyprland.*' | jq -c .channel
splinter-shell ctl --app-id my-shell cmd notifications.set_dnd '{"enabled":true}'
```

`ctl` finds the shell by `--app-id`, else by `SPLINTER_SOCKET` (the path of its socket, `$XDG_RUNTIME_DIR/<app_id>/ipc.sock`),
else it takes the only socket in `$XDG_RUNTIME_DIR`. With one shell running, `--app-id` can go.

**From a key bind: core commands.** Compositors bind keys, not the shell. In Hyprland's Lua config
(0.55 and newer) a bind runs a program, so a key can call any core command directly, with no shell code
involved. Together with the two binds of the next step:

```lua hyprland-binds.lua
-- In ~/.config/hypr/hyprland.lua, next to your other binds. Hyprland runs these commands with its
-- own PATH, so `splinter-shell` has to be on it.
local ctl = "splinter-shell ctl"

-- A core command, straight from the key: no shell code is involved.
hl.bind("SUPER + F9", hl.dsp.exec_cmd(ctl .. " cmd idle_inhibitor.toggle"))

-- Shell logic: the key changes a `ui.*` key and shell.lua does the rest.
hl.bind("SUPER + F10", hl.dsp.exec_cmd(ctl .. [[ cmd ui.toggle '{"key":"dnd"}']]))
hl.bind("SUPER + F11", hl.dsp.exec_cmd(ctl .. [[ cmd ui.toggle '{"key":"cycle_density"}']]))
```

`idle_inhibitor.toggle` flips the idle inhibitor. With several shells running, add `--app-id`.

**From a key bind: the shell's own logic.** A core command is one step. "Toggle do not disturb" is
two, since `notifications.dnd` is a flag with a setter and no toggle, and "cycle through three bar
densities" is the shell's own idea. Put the logic where the shell can see `ui.*`, and change a `ui.*` key
from outside. `ui.toggle` flips a boolean key and replies with the new value, and `ui.set` sets any
JSON value:

```lua lua/actions.lua
-- Actions that other programs can start. Each is a `ui.*` key that `splinter-shell ctl` or a key
-- bind changes, and this file reacts to it.

-- `ui.dnd` holds the wanted state of do not disturb, so seeing the same value twice does no harm.
-- Flip it with: splinter-shell ctl cmd ui.toggle '{"key":"dnd"}'
subscribe("ui.dnd", function(wanted)
  command("notifications.set_dnd", { enabled = wanted == true })
end)

-- `ui.cycle_density` is an action: every change means "go to the next one". A reload replays the
-- last value once, and that must not count, so the file notes now whether there is one to skip.
local densities = { "full", "compact", "hidden" }
local replayed = state.get("ui.cycle_density") ~= nil

subscribe("ui.cycle_density", function()
  if replayed then
    replayed = false
    return
  end
  local current = state.get("ui.density") or densities[1]
  local index = 0
  for i, name in ipairs(densities) do
    if name == current then index = i end
  end
  command("ui.set", { key = "density", value = densities[index % #densities + 1] })
end)
```

Save it as `shell.lua`, reload, add the binds to `hyprland.lua`, and press them. Without a keyboard:

```sh
splinter-shell ctl --app-id my-shell cmd ui.toggle '{"key":"dnd"}'
splinter-shell ctl --app-id my-shell get notifications.dnd
splinter-shell ctl --app-id my-shell cmd ui.toggle '{"key":"cycle_density"}'
splinter-shell ctl --app-id my-shell get ui.density
```

The first gives `{"value":true}` and `notifications.dnd` is `{"enabled":true}`; run them again and it is
off. The third gives `{"value":true}`, and `ui.density` reads `"compact"`, then `"hidden"`, then `"full"`
with each press. `ui.density` is state like any other, so the bar's TypeScript just reads it:

```ts
import { ipc, store } from "@splinter-shell/sdk";

const density = store(ipc, "ui.density");
density.on((value) => {
  // `undefined` until something has set it: treat it as "full"
  const mode = typeof value === "string" ? value : "full";
  console.log(mode);
});
```

**What this can't do.** Be sure these fit before you build on it:

- **No answer comes back.** `{"ok":true}` or `{"value":…}` means the value was stored, not that anyone acted
  on it. With nothing subscribed, nothing happens and nothing says so. There are no arguments beyond one
  JSON value, no return value and no error from the shell's logic.
- **Equal values are not events.** `ui.set` with the value the key already has does nothing, so an
  action needs a value that changes: `ui.toggle`, or a counter you bump.
- **A new subscriber gets the last value.** A reload, or a surface that mounts later, receives the
  last value of every `ui.*` key it subscribes to, as if it had just changed. Keys that hold wanted
  state (`ui.dnd`) don't mind. Actions (`ui.cycle_density`) have to skip that first call, as above.
- **TypeScript runs once per surface.** A bundle is evaluated for every monitor's bar, so an action
  handled there runs once per monitor. Handle actions in Lua, which has one thread, or on a surface that
  is a `singleton` ([config.md](../config.md)). Reading `ui.*` in every surface is fine.
- **`ui.*` is small and not kept.** A key is `snake_case` of at most 64 bytes, a value at most 16 KiB,
  at most 256 keys, and `set` and `toggle` are reserved. A restart forgets all of it.
- **No global shortcuts from the shell.** It sees keys only while one of its surfaces has keyboard
  focus. Everything that must work anywhere is a compositor bind, as above.
- **No percent steps.** Caelestia's `brightness set +10%` is shell logic too. The pattern is the same:
  an action key, a Lua function that reads `brightness.screen` and calls `brightness.set`. It isn't
  part of this page, because it has no machine to run on here.

## Where next

[Write a plugin](plugin-protocol.md) is the protocol, step by step. [SDK](../sdk.md) has the Lua API,
`plugin()` and `ctl` in full, [Plugins](../plugins.md) the specification, and
[services.md](../services.md) every channel you can read or call.
