# Shell plugin protocol (draft spec)

Dec 19, 2026 · @Yago Fernandes De Almeida Pinheiro

## Status

Draft 1.2, 2026-12-21. The research phase closed after two compatibility spikes (see Compatibility experiment); further validation happens through implementation, starting with Splinter. How a host runs unchanged Noctalia plugins lives in a separate, non-normative Noctalia compatibility profile, which is parked. This is an interoperability proposal, not a standard. It becomes a standard only when a second, independent host implements it and shares control of it.

The goal: a plugin’s backend runs unchanged on any conforming shell, and each shell builds its own frontend for it. The spec standardizes observable behavior between a host and a plugin service. How a host implements that behavior is its own business.

Each part carries one of three statuses. **Specified:** settled enough to implement now. **Provisional:** implementable, expected to change with implementation experience. **Deferred:** deliberately out of current scope, with room left for it in the design. Governance stays lightweight, and meaningful decisions are left open for prospective co-designers.

| Part | Status | Notes |
| --- | --- | --- |
| Envelope, message types, value model, identity, handshake, errors | Specified |  |
| Readiness and the pre-ready snapshot | Specified | Inferred readiness for legacy code belongs to profiles |
| State, availability, commands | Specified | Default command deadline is provisional |
| Events and backpressure | Provisional | Queue bound and drop policy open; loss is always visible |
| Frontend connections | Provisional | Transport is host-specific; associating independent frontends is deferred |
| Access: private by default, provided capabilities, sensitive data | Specified | Discovery, consent and composition deferred |
| Trust model | Specified | Trusted plugins; isolation deferred |
| Lifecycle and session messages | Specified |  |
| `system.log`, `system.exec@1` | Specified |  |
| `system.fs@1`, `system.http@1`, `system.clipboard@1`, `system.open@1`, `shell.notify@1`, `shell.outputs@1` | Provisional | Shapes come from one spike |
| Candidate capabilities | Deferred |  |
| `exec` runtime profile | Specified |  |
| `luau@1` runtime profile | Provisional | Room left in the design; async style, release and root name open |
| Package manifest | Provisional |  |
| Service interface description | Deferred | Format open |
| Conformance suite and reference host | Provisional |  |
| Noctalia compatibility profile | Deferred | Separate document, parked after spike 2 |
| Name and governance | Deferred |  |

Open decisions are marked **Open decision:**, where they apply. The last section indexes them.

**Open decision:** the name. “Shell Plugin Protocol (SPP)” is the working name; check for collisions before anything is published.

**Open decision:** governance once a second project joins. Proposed: a neutral organization and repository, public decision records, maintainers from each implementing project, and no founder privileges.

## Design principles

Every decision in this spec, including the authors’ own, is judged against these seven.

1. **Preserve host autonomy.** Hosts keep control of their architecture, runtime, UI and native APIs.
2. **Preserve existing investments.** Adoption is incremental. Existing plugins keep working on their home shell unchanged.
3. **Standardize observable behavior.** If an independent observer cannot see it, the spec does not dictate it.
4. **Enable independent participation.** Anyone can implement a host, publish a plugin, add a runtime or define an extension without approval.
5. **Require explicit trust.** Interfaces declare their audience and sensitivity. Hosts enforce access by local policy.
6. **Standardize through experience.** A shared capability exists because two independent implementations needed it, not because it looked tidy.
7. **Distribute ownership.** No implementation, runtime or founding project holds permanent authority over the spec.

The test for the whole effort: if Splinter disappeared tomorrow, would Noctalia and another shell still have a reason to maintain this protocol?

A working check against principle 3: every feature is walked through four imaginary hosts (Splinter in Rust with a typed broker, Noctalia with its Luau runtime, a minimal C shell with only external processes, a Python shell with an async loop). If one of them must adopt another’s internals, the feature is wrong.

## Concepts and conformance profiles

A host claims conformance per profile. Protocol compliance (does the host speak the protocol correctly?) is separate from plugin compatibility (can this host run that plugin?).

| Term | Meaning |
| --- | --- |
| Host | The shell process that brokers messages and runs plugin services. |
| Plugin | A package: one manifest, at most one service, zero or more frontends. |
| Service | The headless backend. The portable part. |
| Frontend | Shell-specific UI. It reads state, calls commands and listens for events. Opaque to the spec. |
| Capability | A named, major-versioned interface, such as `system.exec@1`. Provided by the host, a vendor extension or, later, another plugin. |
| Runtime profile | A standardized execution environment, such as `exec` or `luau@1`. The host decides how to satisfy it. |
| Binding | A language API over the protocol (Luau, TypeScript, Rust). Idiomatic per language; not part of the wire. |

| Profile | Contract | Required for |
| --- | --- | --- |
| Core | Envelope, value model, identity, handshake, state, commands, events, lifecycle, access model, errors | Every host |
| Execution profiles | `exec` (child processes on stdio JSON lines) and `luau@1` (standardized Luau environment) | At least one; `exec` recommended as the interoperability baseline |
| Standard capabilities | Each `shell.*` and `system.*` capability, claimed one by one | Per capability |
| Package | `plugin.toml`, layout, settings, translations | Hosts that install plugins |

A conforming host is Core plus at least one execution profile, and it declares which ones it supports. Two conforming hosts may share no execution profile, so a plugin’s compatibility is a separate, declared fact.

| Host | Core | `exec` | `luau@1` |
| --- | :-: | :-: | :-: |
| Noctalia (hypothetical) | yes |  | yes |
| Minimal shell | yes | yes |  |
| Splinter (proposed) | yes | yes | yes |
| Reference host | yes | yes | yes |

**Open decision:** minimum conformance. Option A, proposed: Core plus any standardized execution profile, with `exec` recommended. Option B: mandate `exec` deliberately and document why, if universal executable portability is a hard goal.

The layers evolve separately: transports know nothing about Luau, the core knows nothing about wallpapers, and a binding never exposes JSON envelopes.

## Core protocol

The core is three message kinds, a handshake and a value model. Everything else is a capability.

### Envelope

One JSON object per message: `{v, type, id?, key?, payload?}`. `v` is the protocol version (1). `key` is a dotted name. `id` correlates a request with its reply and is scoped to one connection. Unknown fields are ignored.

| Kind | Message types |
| --- | --- |
| Session | `hello`, `welcome`, `reject`, `ready`, `stop`, `suspend`, `resume` |
| State | `set`, `unset`, `get`, `watch`, `unwatch`, `value` |
| Command | `handle`, `unhandle`, `call`, `cancel`, `result`, `error` |
| Event | `emit`, `on`, `off`, `event` |

The in-process Luau profile need not serialize anything, but its observable behavior must match the envelope exactly.

### Value model

- Every payload is a JSON value (RFC 8259). Integers are exact only within ±2^53.
- Absent and `null` differ. A `value` message without a `payload` field means the key has no value.
- Values are snapshots. Mutating a table after publishing it changes nothing on the bus.
- Functions, cycles and non-JSON values are rejected with `invalid` at the sender’s boundary.
- An empty object and an empty array are distinct; each binding documents how it spells them.

Empty containers stay strictly distinct: `[]` is an array and `{}` is an object, and changing one into the other is a change. Bindings for languages with a single table type (Luau) must provide explicit empty-array and empty-object constructors. Ambiguity in unchanged legacy code is handled by the compatibility profile that runs it, never by relaxing the core.

### Identity

The host assigns each service its plugin id from the installed package and the connection it opened. `hello` restates the id for diagnostics only and never establishes it. A mismatch is a `reject`.

Plugin ids are `<namespace>/<name>`, using lowercase letters, digits, `-` and `_`, and never `.`. A key `plugin.<id>.<local>` therefore splits at the first `.` after the id, even when the local key contains dots (`plugin.noctalia/timer.timer.state`). Keys travel absolute on the wire; relative keys exist only in bindings.

### Handshake and negotiation

1. The service sends `hello`: `{plugin, spec: 1, requires, optional}`, copied from its manifest. Entries look like `system.http@1`.
2. The host resolves one major version per capability for this connection and answers `welcome` with `{host, caps, context}`. `caps` maps each granted name to its major, for example `{"system.http": 1, "shell.notify": 1}`. It lists only what was requested and granted.
3. If a required capability is missing or denied, the host sends `reject` with the names and does not start the service.

Because each connection sees exactly one major per capability, a key like `system.http.request` is never ambiguous. A host may implement several majors internally.

### Readiness

After `welcome`, a service initializes and reconciles external resources, then sends `ready`. The host reports the service as `running` only from `ready`. State the service publishes before `ready` is held by the host, coalesced to the last value per key, and becomes visible to watchers as one snapshot at `ready`, so a half-initialized service cannot publish something false. The snapshot promises the final value of each key, not the order in which keys were written. A service that does not send `ready` within the host’s start deadline is treated as crashed.

The spike motivated this: a restarted recorder published `idle` for 56 ms while capture was still running, because its process check had not returned yet.

For a native service, `ready` is an explicit declaration that initialization and reconciliation are complete. A compatibility binding running unchanged legacy code can only infer it; such a barrier is best-effort, must have a bounded fallback, and its limitations belong in that profile.

### Frontend connections

A frontend connects with `hello` carrying `{role: "frontend", for: "<plugin id>"}` instead of a manifest’s requirements. The host establishes its identity from the package or the association (see Access model), never from `hello`. An associated frontend gets the plugin’s private access; any other gets only public capabilities. Frontends use the same messages as services but cannot `handle` commands or write state. The transport is host-specific; the messages are not.

### Errors

`{code, message, data?}`. Core codes: `not_found`, `denied`, `invalid`, `unavailable`, `timeout`, `cancelled`, `conflict`, `internal`.

## Message semantics

These rules are where independent implementations drift apart, so each one maps to a conformance test.

### State

- Retained: the host stores the last value per key and nothing more. It is never persisted across host restarts; a service that needs persistence writes to its data directory.
- `watch` delivers the current value, or absent, before any later update. The snapshot and the subscription are atomic.
- Writing a value deep-equal to the current one notifies nobody.
- Updates to one key arrive in write order. There is no multi-key transaction; publish one object under one key when values must change together.
- State belongs to the service instance that wrote it. When that instance stops or crashes, every key it owns becomes absent and watchers are told so. A restarted instance starts empty.
- Host-owned keys, such as a plugin’s resolved config, are not tied to the service and survive its restarts.
- Subscriptions are held by the host and survive the owner’s restarts; watchers simply see absent, then the new values.

### Availability

The state of a service is not the state of the world. When the recorder’s service crashes, its `status` disappears, but gpu-screen-recorder may still be capturing. A frontend that reads absent as “not recording” would lie to the user.

- Absent means unknown or unavailable. It never means false, zero, empty or a default. Bindings expose absent as a value distinct from every JSON value, and frontends render it as unknown.
- Service availability is observable independently of published state, through the host-owned key `bus.service.<plugin-id>`: `{state: "starting" | "running" | "stopping" | "stopped" | "crashed", since}`.
- A service reconciles external resources when it starts, before publishing state. A restarted recorder first checks whether its capture is still running, then publishes `status`.

A failure is observable with its cause. `crashed` carries a `reason`: `exit`, `start_timeout` (no `ready` in time) or `overloaded` (the service fell behind its delivery bound). A host never fails or stalls a service silently.

### Commands

- One handler per key. A second `handle` on the same key fails with `conflict`.
- The caller receives at most one terminal reply: `result` or `error`.
- If the handler’s instance disconnects with the call pending, the host replies `unavailable`. If the call outlives its deadline, the host replies `timeout`. A caller may pass `timeout_ms`; otherwise the host default applies.
- Replies that arrive after the terminal reply are discarded.
- Nothing retries automatically. A crash after the side effect but before the reply is visible to the caller only as an error, so services should prefer idempotent commands (`start`, `stop`) over toggles.
- `cancel` is best-effort. The handler may still finish; the caller then receives `cancelled` and the late result is dropped.

**Open decision:** the default command deadline. Proposed: 30 s, overridable per call.

### Events

- Delivered only to listeners present at emit time. Never retained or replayed.
- Per sender, events arrive in emit order.
- Each consumer has a bounded queue of at least 256 events. On overflow the host drops the oldest and delivers a `bus.dropped` event with the count, so a slow plugin cannot grow host memory.

Loss is always visible. A host drops events only as above, announced by `bus.dropped`. It never drops a command; a stream that carries commands is delivered in order or failed visibly, with the receiver reported as `overloaded`.

**Open decision:** whether the queue bound and drop policy are fixed by the spec or only a minimum, as proposed here.

## Access model

Everything a plugin publishes is private unless a public capability it declares includes it. Discovery, authorization and isolation are separate questions, and Draft 1 answers the first two.

### Namespaces

| Namespace | Owner | Holds |
| --- | --- | --- |
| `plugin.<id>.*` | That plugin’s service | Its state, commands and events. A service writes keys relative to its own scope: `status` lands on `plugin.<id>.status`. |
| `shell.*` | Host | Standard capabilities for the jobs a shell does: notifications, outputs, later launcher and theme. |
| `system.*` | Host | Standard capabilities for general tools: exec, fs, http, clipboard, open, log. |
| `bus.*` | Host | Protocol-level notices such as `bus.dropped`. |
| `<vendor>.*` | That shell | Extensions such as `noctalia.wallpaper` or `splinter.ui`. Hosts ignore vendor keys they do not know. |

No service can write keys outside its own `plugin.<id>` scope.

### Default access

Three kinds of consumer are distinguished, so repository ownership never becomes a prerequisite for interoperability:

| Consumer | Example | Access |
| --- | --- | --- |
| Bundled frontend | `frontends/noctalia/` inside the package | Everything the plugin has, private included |
| Independently distributed frontend | A Splinter UI for a Noctalia plugin, maintained by someone else | Private access only once associated with the service; the mechanism is open (below) |
| Unrelated plugin | A universal launcher using a password manager | Only interfaces the plugin declares as public |

| Resource | Default |
| --- | --- |
| Plugin state, commands, events | Private: own service and associated frontends |
| Host capabilities | The granted subset of what the manifest requested |
| Plugin config | Private |

### Provided capabilities

Host features and plugin features are described the same way: as named, major-versioned capabilities. A plugin declares what it provides in its manifest, grouping its keys into capabilities with a visibility and a sensitivity.

```toml
[[provides]]
capability = "noctalia.bitwarden.status@1"
visibility = "public"
state = ["status"]
events = ["synced"]

[[provides]]
capability = "noctalia.bitwarden.vault@1"
visibility = "private"
sensitive = true
commands = ["unlock", "search", "copy", "lock", "sync"]
```

The host enforces these declarations: only keys in a public capability are reachable by unrelated plugins, and a key in no capability is private. A declaration states the maximum intended exposure; the host or the user may narrow it.

| Feature | Draft 1 | Later |
| --- | :-: | :-: |
| Declare provided capabilities | yes |  |
| Version them | yes |  |
| Declare visibility and sensitivity | yes |  |
| Host-enforced exposure | yes |  |
| Discover interchangeable providers |  | yes |
| Resolve plugin dependencies |  | yes |
| User-mediated access grants |  | yes |
| Choose between competing providers |  | yes |

### Sensitive data

A key in a capability marked `sensitive` must never appear in host logs, traces, crash reports, on-disk caches or command history. Payloads of sensitive commands are redacted in any diagnostic output. Bitwarden’s `unlock` and `search` are the reference case.

Filtering happens in the host, before serialization. A consumer never receives a key it did not subscribe to or may not read; filtering after delivery, in the client, does not count. Spike 2 showed why: a store that broadcast every key sent Bitwarden’s password-carrying `command` to frontends subscribed only to `status`.

### Trust

Draft 1 uses a trusted-plugin model and says so: an `exec` service, or any service granted `system.exec`, runs with the authority of the user running the shell. The access model protects interactions the host mediates; it is not a sandbox. Process isolation is out of scope for Draft 1.

**Open decision:** how an independently distributed frontend becomes associated with a service. A candidate is a `for = "noctalia/screen_recorder"` field plus user or host-policy approval, but the mechanism is deliberately left open for co-designers.

**Open decision:** discovery, dependency resolution, composition and consent for plugin-provided capabilities. Deferred until a real cross-plugin use case exists on two hosts.

## Lifecycle and plugin context

Everything a service learns about itself arrives over the protocol, so `exec` and `luau@1` services see the same facts.

### Instances

- One service instance per plugin per host session. Output-specific behavior is modeled in the service’s own state and command arguments (for example, `start({output})`), not by separate instances.
- The host restarts a crashed instance with exponential backoff. Each restart is a new instance with empty state.

### Context in `welcome`

```json
{
  "host": {"name": "splinter", "version": "0.1.0"},
  "caps": {"shell.notify": 1, "system.exec": 1},
  "context": {
    "plugin": "noctalia/screen_recorder",
    "dirs": {"package": "...", "data": "...", "cache": "..."},
    "locale": "pt-BR"
  }
}
```

Config is not in `welcome`. It is the host-owned state key `plugin.<id>.config`, resolved from the manifest’s settings and the user’s choices. Watching it is how a service reacts to settings changes.

Translations are package files (`translations/<locale>.json`). Looking up a string is a binding helper, not a protocol message.

### Session messages

| Message | Direction | Meaning |
| --- | --- | --- |
| `suspend` | host to service | The session is idle or locked. Stop polling; keep state. |
| `resume` | host to service | Undo `suspend`. |
| `stop` | host to service | Clean up and exit. For `exec`, the host sends SIGTERM after a 3 s grace period, then SIGKILL after another 2 s. |

`stop` carries `{reason}`: `disable`, `uninstall`, `reload` or `shutdown`. While `stopping`, a service may still call capabilities; cleanup often needs them (the recorder spawns a helper in its exit handler). An exit the host did not request is a crash, even with code 0.

What happens to child processes when a service stops is defined by `system.exec`, below.

## Standard capabilities

Draft 1 standardizes eight capabilities that the reference plugins actually use. Everything else waits until a real plugin needs it on two hosts.

| Capability | Commands | State and events |
| --- | --- | --- |
| `system.log` (always granted) | `write({level, msg, fields?})` |  |
| `system.exec@1` | `run({argv} or {sh}, opts)` returns `{code, signal?, stdout, stderr}`; `spawn` returns a handle; `signal(handle, sig)` | event `system.exec.exited` with `{handle, code, signal?}` |
| `system.fs@1` | `read`, `write`, `list`, `stat`, `mkdir`, `rename`, `remove` |  |
| `system.http@1` | `request({method, url, headers?, body?, timeout_ms?})` returns `{status, headers, body}` |  |
| `system.clipboard@1` | `get()`, `set({text, clear_after_ms?})` |  |
| `system.open@1` | `uri(uri)`, `reveal(path)` |  |
| `shell.notify@1` | `send({title, body?, icon?, actions?})` returns an id; `close(id)` | event `shell.notify.action` with `{id, action}` |
| `shell.outputs@1` |  | state `shell.outputs` (list of `{name, width, height, scale}`), `shell.output.focused` |

### Process semantics for `system.exec`

The recorder is the acceptance test for this capability.

- A handle owns a process group. `signal` accepts `INT`, `TERM`, `KILL`, `HUP`, `USR1`, `USR2`.
- The host reports every exit of a spawned process with `system.exec.exited`.
- When a service instance stops or crashes, the host sends `TERM` to every process group it owns, then `KILL` after 3 s, unless the process was spawned with `detach = true`.
- `run` captures output up to a limit (1 MiB per stream by default) and reports truncation.

* `system.exec.exited` reports the exit of the process the handle started (the group leader). The handle stays valid until the whole group is empty, and stop-time cleanup includes groups whose leader already exited. A `cmd &` launch (how Bitwarden starts `bw serve`) has a leader that exits at once while the group lives on.
* Deadlines are per call. A command that waits on a person (`slurp`, a portal picker) cannot share one default with a quick probe, so `run` takes `timeout_ms` and a host may only cap it. On deadline the host kills the group and returns `timeout` with the partial output in `data`.
* Handles belong to one service instance. A new instance cannot use a previous instance’s handles.

**Open decision:** whether a restarted service can re-adopt a detached process it started earlier (for example, a recording that should survive a service crash).

`clear_after_ms` on `system.clipboard.set` clears the clipboard only if it still holds the text that was set, so a password copy never wipes something the user copied afterwards.

Additions from the spike, all non-breaking within `@1`:

- `shell.notify.send` takes `urgency`: `low`, `normal` or `critical`.
- `system.clipboard.set` takes `mime` (default `text/plain;charset=utf-8`); the recorder copies `text/uri-list`.
- `system.fs.read` and `write` take `encoding`: `utf8` (default) or `base64` for bytes.
- `system.open` takes an optional `activation_token` for focus handoff.
- `shell.output.focused` is the output name as a string. `shell.outputs` entries add `x`, `y` and `refresh`.

Payload shapes for every Draft 1 capability will be written as interface descriptions, starting from the spike host’s `host/caps.ts`.

### Candidates

These have clear use cases but no second implementation yet. Each starts as a vendor extension and graduates through the process in Extensions and versioning.

| Candidate | Why it waits |
| --- | --- |
| `shell.launcher` (toggle, open, close) and `shell.launcher.provider` (register a search provider) | Launcher models differ between shells; the provider interface needs Bitwarden and kaomoji ported first |
| `shell.theme` | Needs a small semantic color baseline every shell can map; Material 3 roles as an optional profile on top |
| `shell.osd`, `shell.lock`, `shell.wallpaper` | Simple, but no portable plugin needs them yet |
| `system.session` (suspend, reboot, logout) | No portable plugin needs it yet |

**Open decision:** the semantic color roles a future `shell.theme@1` guarantees.

## Runtime profiles

The protocol does not care what language a service is written in. A package names a runtime profile, and the host decides how to satisfy it: embedded, through a shared runner process, or not at all.

|  | `exec` | `luau@1` |
| --- | --- | --- |
| Required by | Recommended baseline | Optional |
| What it is | Any executable speaking the protocol | Luau source run in a standardized environment |
| Transport | JSON lines on stdin and stdout; stderr is the service’s log | In-process host functions, or a shared Luau runner over `exec` |
| Typical use | Heavy work, existing binaries, Rust, Python, Go | Most plugins; Noctalia’s existing ecosystem |

### `exec`

- The host starts `service.entry` with the package directory as working directory and `SPP_PLUGIN` set to the plugin id.
- The service writes `hello` first. Nothing else is valid before `welcome`.
- One message per line, UTF-8, no line longer than 16 MiB.

### `luau@1`

Luau is the first-class, best-supported runtime, and it is the obvious one for Noctalia’s ecosystem. It is never required: a host may support `luau@1` alone, `exec` alone, or both. A host without an embedded VM can satisfy `luau@1` by launching a shared reference runner as an `exec` service.

- Sandbox: no `io`, `os.execute`, `loadstring`, or `require` outside the package. All I/O goes through granted capabilities.
- Runtime library: `task.delay`, `task.every`, `task.cancel` for timers, plus `json` helpers.
- The binding follows Noctalia’s naming where nothing semantic forces a change: `state.set`, `state.get`, `state.watch`, `getConfig`, `tr`, callback-style async. Real commands with replies are the one deliberate addition.
- Type definitions ship as a `.d.luau` file for luau-lsp.
- Same observable behavior as `exec`, including the value model and snapshot rule.

A sketch of the binding over the protocol:

| Luau binding | Protocol operation |
| --- | --- |
| `state.set("status", s)` | `set plugin.<id>.status` |
| `getConfig("video_source")` | `get plugin.<id>.config` |
| `cmd.handle("start", fn)` | `handle plugin.<id>.start` |
| `notify(title, body)` | `call shell.notify.send` |
| `runAsync(argv, cb)` | `call system.exec.run` |

**Open decision:** async style in the Luau binding. Proposed: callbacks as the primary form, because Noctalia plugins already use them, with a coroutine form that yields and supports cancellation.

**Open decision:** which Luau release `luau@1` guarantees, and how the profile is versioned when Luau changes.

**Open decision:** the binding’s root name. Proposed: a neutral global (`spp`), with hosts free to alias it, so Noctalia could expose it under its own name.

## Package

One manifest, `plugin.toml`, keeping Noctalia’s conventions: TOML, the `[[setting]]` schema and the `translations/` folder are reused as they are.

```
screen_recorder/
  plugin.toml
  README.md
  service/
    main.luau
    interface.json        # optional
  frontends/              # optional; frontends may ship separately
    noctalia/
    splinter/
  translations/
    en.json
```

```toml
id = "noctalia/screen_recorder"
name = "Screen Recorder"
version = "1.6.2"
license = "MIT"
spec = 1
requires = ["system.exec@1", "shell.notify@1", "shell.outputs@1"]
optional = ["system.clipboard@1", "system.open@1"]
system_deps = ["gpu-screen-recorder", "slurp"]

[service]
runtime = "luau@1"
entry = "service/main.luau"
interface = "service/interface.json"

[[provides]]                # keys in no capability stay private
capability = "noctalia.screen_recorder@1"
visibility = "public"
state = ["status"]
events = ["saved"]

[[setting]]
key = "video_source"
type = "select"
default = "portal"
options = ["focused", "portal", "region"]

[ext.noctalia]
frontend = "frontends/noctalia"

[ext.splinter]
frontend = "frontends/splinter"
```

### Settings and translations

The `[[setting]]` schema (`string`, `bool`, `int`, `select`, `folder`, `glyph`, with `min`, `max`, `options`, `visible_when`) lets any host generate a settings UI. Resolved values arrive as `plugin.<id>.config`.

### Service interface

A package may describe its own state, commands and events in a machine-readable file, so a shell author can build a frontend without reading the service source. It also enables generated TypeScript and Luau types, mock services and compatibility checks between versions. Draft 1 designs for it and does not mandate it.

**Open decision:** the interface description format. Candidates: JSON Schema per key, or a small purpose-built IDL that compiles to JSON Schema.

### Frontends

Frontends may ship inside the package or as separate packages. A separate frontend names the service it is for. How it gains private access is an open decision (see Access model); a candidate form:

```toml
id = "splinter/screen-recorder-ui"
for = "noctalia/screen_recorder@1"
```

Portability creates no maintenance obligation: a Noctalia plugin author never has to accept or test a Splinter frontend. Frontend entries (widgets, panels, layers) are declared by each shell in its own `[ext.<shell>]` table or frontend package.

## Extensions and versioning

Capabilities version independently, so no single integer like Noctalia’s `plugin_api = 56` gates everything.

### Versioning

- A capability name carries its major version: `system.http@1`. A breaking change ships as `@2`.
- Each connection negotiates exactly one major per capability (see Handshake). A host may implement several majors.
- Additions that break nobody (an optional field, a new error code, a new event) do not bump the major. Consumers ignore fields they do not know.
- `spec = 1` covers the Core profile only and should almost never change.

### Maturity

| Level | How it gets there |
| --- | --- |
| Experimental | Anyone publishes a capability under their own namespace (`noctalia.umbriel@1`, `splinter.workspace-groups@1`). No approval, no waiting. May stay here forever. |
| Candidate | Two independent implementations want it, the interface is written down, conformance tests exist, and someone maintains it. |
| Standard | Implementations demonstrably interoperate, a public review period has passed, and participating maintainers agree. It moves into `shell.*` or `system.*`. |

A vendor capability that graduates keeps working under its old name for at least one major cycle on the host that introduced it.

Maintaining the spec and maintaining an implementation are separate roles. Writing the Luau runner or the Rust SDK grants no authority over the protocol.

## Host adapters, conformance and reference host

No host replaces its internal architecture to participate. Each one puts an adapter at its plugin boundary.

### Host adapters

- **Splinter** keeps its typed internal bus (Rust-owned schemas, `ext.<name>.*` channels, its own envelope). A Splinter adapter translates between that bus and this protocol at the plugin edge. Splinter’s internal choices, such as its event cache, are not part of the spec.
- **Noctalia** can satisfy `luau@1` with its existing Luau runtime, mapping the binding onto `noctalia.*` facilities, and add `exec` support when it chooses.
- **Any other shell** can start with Core and Exec, and run Luau plugins through the shared reference runner.

### Conformance suite

A headless test suite that any host runs against itself. It is worth more than more prose: two careful readers of this document will still disagree somewhere, and the suite is where those disagreements surface. Draft 1 tests include:

- `watch` returns the current value before later updates
- a late event listener receives no past event
- a service crash makes its state absent for watchers
- a pending command fails with `unavailable` on disconnect
- a late command reply is discarded
- a plugin cannot write another plugin’s keys
- a plugin cannot read another plugin’s private state
- a sensitive payload never appears in host logs
- a missing optional capability still lets the service start
- a missing required capability prevents it
- the same values round-trip identically over `luau@1` and `exec`
- processes owned by a stopped service are terminated

### Reference host

The reference host is a small headless host in TypeScript on Bun, `plugin-host`, built from this specification alone. It imports no Splinter or Noctalia code, reuses neither project’s SDK or internal types, and assumes neither project’s channel conventions. If writing it requires reading either codebase, the spec has a gap. It has three jobs: run the conformance suite, expose assumptions both real hosts happen to share, and serve as a dev tool.

```sh
plugin-host run ./screen_recorder --outputs DP-1,HDMI-A-1 --locale en
```

It simulates outputs, notifications, config changes and lifecycle events, so a plugin author can exercise a service without launching a desktop shell. That tool is useful to Noctalia developers whether or not Splinter exists.

## Worked examples

Both examples are checked against the Noctalia official plugin sources. The recorder ports with small changes; Bitwarden needs a real refactor, which makes it the better test.

### screen\_recorder

**Today:** a headless service drives gpu-screen-recorder. The widget and control-center tile write a `command` state key carrying an action plus the output focused at click time; the service publishes `status` and `regionIndicator`. Stopping and saving replays work by finding the recorder with `pgrep` and sending `INT` or `USR1`, with a `KILL` 3 s later as fallback.

**Under this spec:**

| Concern | Mapping |
| --- | --- |
| Commands | Real commands: `start`, `stop`, `toggle`, `replay-start`, `replay-stop`, `replay-toggle`, `replay-save`, each taking `{output, source?}` |
| Output context | Captured by the frontend at invocation and passed in. The service never looks it up later, which would race with the user switching monitors. |
| Process control | `system.exec.spawn` returns a handle; `signal(handle, "USR1")` saves the replay; `system.exec.exited` replaces polling with `pgrep` |
| Cleanup | The host terminates the recorder’s process group when the service stops, replacing the hand-written `onExit` logic |
| State | `status` (public capability) and `regionIndicator` (private); both become absent if the service crashes, and frontends show that as unknown, never as “not recording”; the restarted service checks for a running capture before republishing |
| Notifications | `shell.notify.send` with `open` and `reveal` actions; clicks arrive as `shell.notify.action` |
| Overlay | `noctalia.layer.show` is gone from the service. Each frontend shows its own overlay while `regionIndicator` is present. |

This plugin is the acceptance test for `system.exec`.

### bitwarden

**Today:** the service starts `bw serve` on 127.0.0.1 and polls its status. The launcher calls the `bw serve` HTTP API itself to list items and fetch one, then caches, fuzzy-ranks and discards stale results locally. Frontends drive the service by writing a `command` state key.

**Under this spec,** every vault access moves behind the service, because a launcher reaching a local HTTP port directly bypasses the access model entirely.

| Interface | Kind | Access |
| --- | --- | --- |
| `status` `{loggedIn, locked, syncing, lastSync}` | state | public, in `noctalia.bitwarden.status@1` |
| `unlock({password})` | command | private, sensitive |
| `search({query})` returns item summaries | command | private, sensitive, cancellable |
| `copy({itemId, field})` | command | private; uses `system.clipboard.set` with `clear_after_ms` |
| `lock()`, `sync()` | command | private |
| `synced` | event | public, in `noctalia.bitwarden.status@1` |

Search is called on every keystroke, so a frontend cancels the previous call before issuing the next; that exercises `cancel` and late-reply discard. The `bw serve` process is spawned through `system.exec` and dies with the service, replacing today’s `pkill` by port.

This plugin is the acceptance test for the access model and sensitive data.

## Compatibility experiment

The research phase ran two experiments and is closed. Running real Noctalia services, instead of designing first and citing a shim as proof, is how this draft learned what it must say.

```
Existing Noctalia plugins
  -> compatibility shim (57 noctalia.* calls; the spike implemented 35)
  -> observed behavioral requirements
  -> protocol specification
  -> independent implementation (plugin-host)
  -> interoperability tests
```

The shim is an experimental input. Its findings go in a separate compatibility report, never straight into the normative text. A finding changes the spec only through an explicit decision.

### First run, 2026-12-21

The spike (`caelestia-zig/spp-shim-spike/`, report in `REPORT.md`) ran `example`, `timer`, `world_clock`, `screen_recorder` and `bitwarden` (logged out) with zero source lines changed, using a TypeScript/Bun host built from this spec and a Lune runner over `exec`.

| Finding | Where it went |
| --- | --- |
| Noctalia frontends use state as a command channel: every write notifies, watch does not replay, frontends write state | Noctalia compatibility profile, through a dedicated compatibility state store. Core state semantics unchanged. |
| Restarted recorder published false `idle` for 56 ms | `ready` message (Core protocol) |
| Frontends had no way to connect | Frontend connections (Core protocol) |
| Ids with `/` and keys with `.` could not be split | No `.` in plugin ids (Identity) |
| Empty array versus object | Strict empty containers in the core; explicit constructors in Luau bindings; legacy ambiguity handled by the profile (Value model) |
| Leader versus group exit, per-call deadlines, calls while stopping | `system.exec` and Lifecycle |
| Urgency, MIME, bytes, activation token | Capability additions |
| Noctalia keeps state across service restarts; Draft 1 clears it | Core keeps instance-owned state (the crash test backs it); the compatibility profile keeps Noctalia’s plugin-lifetime store |
| Bitwarden’s panel sends the master password through a shared state key | Motivates its vault refactor (Worked examples) |

### Second run, 2026-12-21

Spike 2 (`REPORT-2.md`) compared three state models on the same five services. Acceptance tests and predicted results were committed before two of the models existed, and real Noctalia v5.7.0 served as a differential oracle.

| Model | Acceptance tests | Agreement with Noctalia | Model-specific lines |
| --- | --- | --- | --- |
| Spike 1 baseline | 3/10 | 4/8 |  |
| Event mapping | 5/10 | 3/8 | 81 |
| Compatibility store | 10/10 | 8/8 | 114 |

The profile adopted the compatibility store and retired the event mapping. Core state semantics did not change: the public protocol carried two different state models without either adopting the other’s.

| Finding | Where it went |
| --- | --- |
| Shared mutable store, every-write notification, callback ordering, legacy store lifetime | Noctalia compatibility profile |
| Empty-table shape hints, inferred readiness | Noctalia compatibility profile and its Luau binding |
| Explicit readiness and the pre-ready snapshot | Core (Readiness) |
| Observable failure with a reason | Core (Availability) |
| Subscriptions filtered before serialization | Core (Sensitive data) |
| No silent loss of commands | Core (Events) |
| Queue bound of 1024 | Implementation policy |

Noctalia itself silently drops state notifications past 64 queued per script: of 200 writes from one callback, 64 were delivered, while `get` still returned the latest value. A minimal reproducer can go to its maintainers independently of this proposal.

### What comes next

1. **Compatibility.** Done within scope: five unchanged services, 35 of 57 calls implemented, four official services not yet run.
2. **Portability.** Deferred to Splinter’s implementation: one native service under the reference host and Splinter, each with its own frontend.
3. **Reciprocity.** Deferred: a Splinter-side plugin that also runs on Noctalia through `luau@1`.

Approaching Noctalia waits until Splinter implements the core. The pitch stays the same: unchanged services under an independent host, what worked and what didn’t, the small common contract, the open decisions as an invitation, and the queue-loss finding as something useful to them today.

## Open decisions

Thirteen decisions remain open, each marked where it applies. Several are better decided with Noctalia, or once Splinter implements the core, than now.

| Decision | Section | Proposed |
| --- | --- | --- |
| Name | Status | Shell Plugin Protocol (SPP), pending a collision check |
| Governance once a second project joins | Status | Neutral org, public decision records, no founder privileges |
| Minimum conformance | Concepts | Core plus any execution profile, `exec` recommended; or mandate `exec` |
| Default command deadline | Message semantics | 30 s, overridable per call; provisional until Splinter implements it |
| Event queue bound and drop policy | Message semantics | Minimum of 256, drop oldest, never silent; provisional until Splinter implements it |
| Associating an independently distributed frontend | Access model | Left open for co-designers |
| Discovery, resolution and consent for provided capabilities | Access model | Deferred |
| Re-adopting detached processes after a crash | Standard capabilities | Deferred; needs durable service storage |
| Semantic color roles for `shell.theme@1` | Standard capabilities | Small baseline, Material 3 as an optional profile |
| Async style in the Luau binding | Runtime profiles | Callbacks first, coroutine form alongside |
| Guaranteed Luau release | Runtime profiles | Undecided |
| Binding root name | Runtime profiles | Neutral `spp`, hosts may alias |
| Service interface description format | Package | JSON Schema or a small IDL |

Decided since Draft 0: retained state is never persisted; absent state means unknown, never a default, and service availability is its own host-owned key; plugins declare provided capabilities with version, visibility and sensitivity, and anything undeclared is private; bus primitives are message types, not a namespace; launcher, theme, OSD, lock, wallpaper and session control wait as candidates; one service instance per plugin; the reference host is built from the spec alone. Added in 1.1: `ready`, frontend connections, id syntax, strict empty containers with Luau constructors, `system.exec` process semantics, and capability additions. Added in 1.2: a status for each part, visible failure reasons, host-side subscription filtering, and no silent loss of commands.
