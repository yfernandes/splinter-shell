---
id: w2-09-plugin-identity-in-the-broker
title: W2-09 Plugin identity in the broker
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, ipc]
created_at: 2026-12-17
closed_at: null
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

- [ ] The 4 plugin tests from `broker_tests.zig` are ported: identify success, `ext.*` publish, disconnect cleanup, wrong namespace
- [ ] Commands reach the owning plugin and its reply goes back to the caller
- [ ] A plugin that disconnects with a command in flight causes an error reply
- [ ] A plugin can also be registered from its config entry, without an `identify` message (D-09)
- [ ] A plugin is told when one of its event channels gets its first subscriber and loses its last (D-13), through the W0-05 counts
- [ ] Duplicate names and a newer `min_core_version` are refused
- [ ] `cargo test -p splinter-ipc plugin::` passes

## References

- `docs/services.md` → Plugins


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.057Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Revised objective and acceptance replace the zig-shell identify port, min_core_version, socket dependency and config-only registration. After W0-04 and W0-05. Own the pure SPP session in splinter-ipc (plugin module, codec, broker integration and tests). Record the reviewed SPP revision and sample messages in the repo. Test host-bound identity, duplicate ids, handshake order, spoofing and wrong namespace, one granted major per capability, missing requirements, absent optionals and private defaults. Test remote handler conflicts, per-connection ids, deadlines, cancellation, disconnect, late replies, instance cleanup and ready gating. Preserve subscriber hooks for W2-16. Native identify grants no authority. Keep cargo test -p splinter-ipc plugin:: and the existing review and evidence requirements.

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

<!-- docket:task-log:end -->
