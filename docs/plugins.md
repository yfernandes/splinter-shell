# Hosting Shell Plugin Protocol services

Wave 2 implementation plan, 2026-12-21. The working baseline is **SPP Draft 1.2**, pinned in
[reference/spp/draft-1.2.md](reference/spp/draft-1.2.md). That file is a snapshot: don't edit it.
A newer draft gets its own file and an entry under [Spec revisions](#spec-revisions). Pin
example messages in tests before implementing the codec. No build or test should read a
sibling checkout. This page describes Splinter's integration choices. It makes no claim
of conformance.
To write a plugin, start with [Write a plugin](guide/plugin-protocol.md), and see
[Extension recipes](guide/extension-recipes.md) for what to do with one.

## Spec revisions

Draft 1.2 (2026-12-21) replaces 1.1 as the baseline. What it adds, and where it lands here:

| Change in 1.2 | Effect on Splinter |
| --- | --- |
| Every part is marked specified, provisional or deferred | Implement the specified parts first. Queue limits, drop policy and the 30 s command deadline are provisional, so keep them configurable in code |
| `crashed` carries a reason: `exit`, `start_timeout` or `overloaded` | `bus.service.<id>` publishes the reason (W2-09, W2-10) |
| Subscriptions are filtered in the host, before serialization | The frontend bridge never sends a key the client didn't subscribe to or may not read (W2-16) |
| Commands are never dropped silently. Dropped events are announced | Overflowing events produce `bus.dropped` with a count. A service that can't keep up with commands fails as `overloaded` (W2-09, W2-10) |

## What changes when

Waves 0 and 1 keep Envelope v1, Rust schemas, generated TypeScript, the Unix socket,
the SDK and fixture-based development. The config parser resolves [plugin packages](config.md#plugin-packages), and the [supervisor](#supervision) runs them.

Wave 2 hosts a **trusted executable service** with a Splinter frontend. The first
end-to-end example is a Python package using the standard library. It must work headlessly
before the live shell gate. This exercise replaces a separate portability spike.
The package is [examples/plugins/hello](../examples/plugins/hello), and `tests/plugin_hello.rs` runs it
through the supervisor and the broker.

```text
Shell TS / Lua / ctl  →  Splinter typed broker  →  built-in services
                                  ↕
                         SPP adapter (policy and routing)
                                  ↕
                         supervisor ↔ exec child (JSON lines)
```

The broker stays on the main thread. Keep validation, routing, state and session transitions
pure and testable in splinter-ipc. The binary owns packages, process I/O, timers and
supervision on the services thread. Use bounded channels between them. A stalled child
must never block drawing or another service.

## Package and identity

The [shell config](config.md#plugin-packages) selects a package directory.
Its table name is a local alias. The package's `plugin.toml` supplies its stable id,
spec, service runtime and entry, requirements, optional capabilities, exports and settings.
Validate before replacing a running instance. Reject duplicate active ids, invalid aliases,
escaping entries and unsupported runtimes. No implicit fallback to interpreting a package
as a shell command.

Bind one connection per enabled package to its id and a fresh instance token at launch.
Only accept `hello` first. Check id, spec and requests against the package. Resolve one
major per capability from the intersection of requests, policy and host support. Reject
missing requirements without a restart loop. Omit unavailable optionals. Send `welcome`
with grants, host, locale and package, data and cache directories scoped by shell and id.
Keep resolved settings in private host-owned `plugin.<id>.config` across service restarts.

Start with logging and the example's own interface. Add optional host capabilities as
consumers need them. Advertising a capability commits Splinter to its full versioned
behavior. The **exec runtime** launches a service. **system.exec** would let that service
ask the host to launch other programs. Neither implies the other. D-09 still excludes
network access from shell TypeScript.

## Mapping to the typed bus

Example package `example/hello`, configured under alias `hello`. Keep the alias-to-id
mapping explicit. A slash is illegal in a Splinter channel. Replacing punctuation can
collapse distinct ids. Validate the alias as one channel segment and use the original
absolute key for routing and authorization.

| SPP operation | Splinter behavior |
| --- | --- |
| Set `plugin.example/hello.greeting` | Expose public state as `ext.hello.greeting`, wrapped in `PluginState`, with atomic initial snapshot and watch. Suppress deep-equal updates. |
| Unset or disconnect | Invalidate the retained value. Existing and new watchers can distinguish absent from JSON null. Preserve watches across a restart. |
| Emit a transient event | Deliver on `ext-event.hello.<event>`, only to current authorized listeners. Bypass the broker's last-value cache. Queue at least 256 per consumer (1024 now). On overflow drop the oldest and send `bus.dropped` with the count. |
| Handle and call a command | Route to the owning instance. Correlate by connection and request id, honor deadlines and cancellation, fail pending calls on disconnect and discard late replies. Never retry side effects or drop a command silently. |
| Report availability | Track host-owned `bus.service.<id>` separately, with a `reason` when crashed. A missing status is unknown, even if the last value was idle. |

**Channels.** State, events and commands may share a key, so each kind has its own channels
(decided 2026-12-24, W2-16). Envelope v1 stays as it is.

| Export | Channel | Envelope |
| --- | --- | --- |
| State | `ext.<alias>.<key>` | `event`, payload `{"present":true,"value":v}` or `{"present":false}` |
| Command | `ext.<alias>.<key>` | `command`, `reply`, `error` |
| Transient event | `ext-event.<alias>.<key>` | `event`, payload as emitted |
| Any kind whose key is no valid channel | `ext-key.<alias>.<kind>.x<hex>` | as above |

State and commands can share a channel because the envelope's type tells them apart. Events have a
root of their own, so `ext.<alias>.*` matches state only. The third root holds the key's bytes in hex,
so it can't collide. Clients don't build it: they send
`plugins.resolve {"plugin":"hello","kind":"state","key":"Timer.State"}` and get
`{"channel":"..."}`, or an error with the prefix `denied` for anything that isn't public. It works for
every public key and is the typed adapter request the next paragraph asks for.

**Overflow.** The broker keeps up to 1024 transient plugin events per client, and so does the socket
for a client that doesn't read. Past that the oldest goes, and one `bus.dropped {"count":n}` stands
where the gap starts. The client gets it without subscribing. State, commands, replies and built-in
events are never dropped: a socket client that can't take them is disconnected.

**Diagnostics.** Logs, error text and `Debug` output show plugin channels as `<plugin channel>` and
never their payloads.

The prefix example covers representable public keys only. Carry arbitrary local keys
(including mixed case) and message kind in a typed adapter request where direct projection
would be invalid or ambiguous. Keep plugin payloads as validated JSON until an interface
describes them. Generate TS types for the stable Rust boundary. Keep strict JSON types,
including distinct empty objects and arrays. Preserve subscriber counts for demand-driven
work. Any plugin-facing demand signal needs a negotiated Splinter extension.

**Check access before routing, caching or replay.** Enforce ownership on writes, event
emission and handler registration. Only explicitly public exports may reach ordinary
clients, including wildcard subscribers, Lua and ctl. Keep private values and config
out of the shared cache. Associate a frontend through host policy before giving it
private access. A frontend cannot grant itself access via `hello.for`, register handlers
or mutate state. A shared JS context is a single trust domain. Use public exports for
the example and deny private access where no trusted association exists.

Do not include sensitive keys or payloads in diagnostics, malformed-line excerpts, traces
or command history. Test with a synthetic marker. Executables run with the user's OS
authority. These grants govern broker access only. A plugin can itself disclose data
through stderr or external I/O.

## Lifecycle

- Launch the executable entry in the package directory with `SPP_PLUGIN` set. Bound UTF-8
  JSON lines (Draft 1.2 limit 16 MiB), queues and startup time. Handle stderr separately.
- During startup, hold state privately and let the service read its own writes. Publish
  the final snapshot at `ready`. Only then report running. Fail a missed startup deadline as `start_timeout`.
  Never replay intermediate startup values or commands.
- On exit remove handlers, subscriptions owned by the instance and its state. Reject
  replies from old instances. Unexpected exits, including code zero, use the configured
  restart policy with exponential backoff from 1 to 30 seconds. Explicit stops and
  rejected handshakes do not restart automatically.
- Forward suspend and resume when the session source is available. On stop include the
  reason and allow cleanup calls. After 3 seconds send TERM, then KILL after another
  2 seconds if needed. Reap owned processes. Test with fake time and isolated children.
- Reconcile package changes on reload. Preserve unchanged instances. Update settings
  through the config watch. Validate replacement packages before stopping old ones.

## Supervision

`crates/splinter/src/plugins/` runs the packages (W2-10). The numbers below are the current choices
where the draft leaves room.

- **Capabilities.** The host implements `system.log@1` and advertises nothing else. A package that
  requires another one is rejected.
- **Backoff.** 1, 2, 4, 8, 16, then 30 s for as long as it keeps failing. It starts over once a
  service ended 30 s or more after its `ready`. A package that can't be executed counts as a crash.
  A rejected handshake stays down until a reload changes the plugin's package or config.
- **Process group.** Each service leads its own. When the service ends, for whatever reason, what is
  left in the group gets TERM, then KILL after 2 s. A helper that has to live longer must leave the
  group (`setsid`) and is then the plugin's own responsibility.
- **Slow and loud services.** A service that stops reading is `overloaded` at 1024 queued messages
  or 32 MiB. One that writes faster than the host handles is held back by its pipe. stderr and
  complaints about bad lines are limited per second, and the log says how many were left out.
- **Shell shutdown.** The surfaces go first, then every service gets `stop`, so a service that ignores
  it delays the exit by up to 5 s, not the disappearance of the shell. Reloading the UI bundle and
  restarting a crashed surface don't touch services.
- **A daemon that dies without a shutdown** (SIGKILL, abort). The kernel kills each service at once
  (`PR_SET_PDEATHSIG`), without `stop`. Its helpers aren't covered: they only see their pipes close.
- **`suspend` and `resume`** follow `session.sleep`. The session service publishes it whether or not
  anyone subscribes, so this adds no wakeups. The session being idle or locked isn't reported yet.
- **`since`** in `bus.service.<alias>` is Unix time in milliseconds.

## Docket delivery order

Run `./task notes --kind spp-scope` for the amendments to existing issues. They supersede
conflicting zig-shell acceptance criteria. Keep the original task ids for dependencies
and commit evidence. Check prerequisites manually before claiming a task, since Docket
selects by status. W2-15 and W2-16 are discoverable with `./task list --scope w2-surfaces-ext`.

| Work | Depends on | Deliverable |
| --- | --- | --- |
| W2-09 | W0-04, W0-05 | Pure session, grants, ownership and request routing |
| W2-15 | W0-14 through W0-17, W0-26 for reload integration | Package resolution and migration of config and fixtures |
| W2-16 | W2-09, W0-06, W0-08 | Authorized frontend bridge, snapshot, transient delivery and SDK tests |
| W2-10 | W0-18, W2-09, W2-15 | Exec supervision and wiring |
| W2-11 | W2-10, W2-16 | Headless Python example through the real adapter |
| W2-13 | Existing Wave 2 prerequisites | Live example plus the existing memory and idle gates |
| W3-33, W4-06 | Existing parity and release prerequisites | Coverage evidence and tested author recipes |

## Evidence and limits

The first shim ran five unchanged Noctalia service sources. Bitwarden was logged out.
The second compared three models. A dedicated compatibility store passed 10/10 acceptance
cases and matched 8/8 normalized traces recorded on Noctalia 5.7.0. Mapping frontend
writes to events left the timer reading zero after its panel set 60 seconds. The
recorder briefly published idle during recovery while capture continued. These observations
motivate separating legacy behavior from SPP state and requiring an explicit startup barrier.

The experiments used Bun and Lune. They establish neither Rust integration nor cross-host
portability. Spike 2 used a fake recorder. The compatibility store still needs subscription
filtering, visible delivery failures and a readiness policy. See the workspace research
files `../spp/shim-spike/REPORT.md`, `../spp/shim-spike/REPORT-2.md` and
`../spp/noctalia-compat-profile.md` for reproduction details.

Defer Luau runners, Noctalia emulation, third-party frontend association, socket-launched
plugins, provider discovery, additional capabilities and independent-host conformance to
later work. Revisit before promising ecosystem compatibility. None gates the framework.
