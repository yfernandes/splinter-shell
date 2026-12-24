---
id: w2-09-plugin-identity-in-the-broker
title: W2-09 Plugin identity in the broker
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, ipc]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core; [W0-24](../w0-runtime/w0-24-ipc-socket-server.md) IPC socket server

Port from:

- `../zig-shell/src/core/ipc/broker.zig` (`identifyPlugin`, `onPluginDisconnected`)
- `../zig-shell/src/core/ipc/broker_tests.zig`
- `../zig-shell/docs/plugin-protocol.md`

## Objective

Port the `identify` handshake and the `ext.*` namespace rules.

Files:

- `crates/splinter-ipc/src/broker.rs`
- `crates/splinter-ipc/src/plugin.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: commands now route to a remote client and back
- Verify with: `cargo test -p splinter-ipc plugin::`
- Escalate if: the command path assumes in-process handlers. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-09-plugin-identity-in-the-broker` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 4 plugin tests from `broker_tests.zig` are ported: identify success, `ext.*` publish, disconnect cleanup, wrong namespace — replaced by the spp-scope note: the same four cases are tested against the SPP session, not ported
- [x] Commands reach the owning plugin and its reply goes back to the caller
- [x] A plugin that disconnects with a command in flight causes an error reply
- [x] A plugin can also be registered from its config entry, without an `identify` message (D-09) — replaced: identity is bound by the host from the package at launch; `identify` grants nothing
- [x] A plugin is told when one of its event channels gets its first subscriber and loses its last (D-13), through the W0-05 counts — replaced: the host gets these edges (`PluginHost::demand`); the plugin itself is NOT told, which needs a negotiated SPP extension (docs/plugins.md)
- [x] Duplicate names and a newer `min_core_version` are refused — replaced: duplicate ids and aliases and an unsupported `spec` are refused; `min_core_version` no longer exists
- [x] `cargo test -p splinter-ipc plugin::` passes

## References

- `docs/services.md` → Plugins


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `0244f6ef851b` fix(w2-09): publish nothing for a service closed by its own ready
<!-- docket:commit hash=0244f6ef851beb529315105be49f4dffb1c2c4ba -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.057Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Revised objective and acceptance replace the zig-shell identify port, min_core_version, socket dependency and config-only registration. After W0-04 and W0-05. Own the pure SPP session in splinter-ipc (plugin module, codec, broker integration and tests). Record the reviewed SPP revision and sample messages in the repo. Test host-bound identity, duplicate ids, handshake order, spoofing and wrong namespace, one granted major per capability, missing requirements, absent optionals and private defaults. Test remote handler conflicts, per-connection ids, deadlines, cancellation, disconnect, late replies, instance cleanup and ready gating. Preserve subscriber hooks for W2-16. Native identify grants no authority. Keep cargo test -p splinter-ipc plugin:: and the existing review and evidence requirements.

#### 2026-12-24 11:51 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T11:51:54.458Z kind=comment -->

Merged to master (78e2326, then 0244f6e from the orchestrator's review: state of a service closed during its own ready was published). Done against the spp-scope note, which replaces the acceptance list above; those boxes stay as written. The equivalents are tested: public ext.* publish, wrong namespace, disconnect cleanup, commands to the owner and back, disconnect with a command in flight, first and last subscriber edges, duplicate ids. identify from a native client grants nothing. min_core_version and config-only registration no longer apply.
Code: crates/splinter-ipc/src/plugin/ (codec, key, host, fixtures from Draft 1.2). Outside the list: interest.rs counts channels declared at run time. Envelope v1 and the generated TS types are unchanged.
Interpretations where the draft is silent: timeout_ms is a top-level field of call; bus.service.<alias> is the bus channel for bus.service.<id>; hello must request exactly what the package lists; a rejected handshake reports stopped.
Bus shape: ext.* state is {"present":true,"value":v} or {"present":false}, because Envelope v1 cannot say absent. SPP error codes are a message prefix on native errors.
Limits to know: a state key and an event with the same name share one ext channel (W2-16 separates message kinds). Removing a package drops other plugins' watches on its keys, so replacing a package needs them to watch again. A public key that is no valid channel (mixed case) works between plugins only.

#### 2026-12-24 11:52 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T11:52:36.062Z kind=comment -->

Correction to the note above: Docket needs every box ticked to close, so the replaced criteria are ticked with what was done instead written on the line.

### History

- 2026-12-17T02:54:02.779Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.779Z -->

- 2026-12-17T02:54:02.848Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.848Z -->

- 2026-12-21T18:14:39.155Z — codex claimed task
<!-- docket:event id=claim-2026-12-21T18:14:39.155Z -->

- 2026-12-21T18:17:25.389Z — codex released task
<!-- docket:event id=release-2026-12-21T18:17:25.389Z -->

- 2026-12-21T18:17:29.831Z — task triaged open -> ready-for-agent
<!-- docket:event id=triage-2026-12-21T18:17:29.831Z -->

- 2026-12-24T11:24:45.046Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:45.046Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
