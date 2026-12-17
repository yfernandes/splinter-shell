---
id: w1-19-bluetooth-commands
title: W1-19 Bluetooth commands
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W1-18](../w1-services/w1-18-bluetooth-state-service.md) Bluetooth state service

Port from:

- `../zig-shell/src/services/bluetooth/service.zig` (`handle*`)

## Objective

Power, scan, connect, disconnect, pair and remove.

Files:

- `crates/splinter-services/src/bluetooth/commands.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| bluetooth | `bt.adapters`, `bt.devices` | `bt.set_powered`, `.scan`, `.connect`, `.disconnect`, `.pair`, `.remove` | S | hand (BlueZ ObjectManager) | 1 |

Owns: `bt.set_powered`, `bt.scan`, `bt.connect`, `bt.disconnect`, `bt.pair`, `bt.remove`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: six small calls with long timeouts
- Verify with: `cargo build && cargo test -p splinter-services bluetooth::`, then a live-session run by Yago
- Escalate if: pairing needs a PIN agent: that is Later, reply with an error. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- No pairing agent.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-19-bluetooth-commands` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Slow calls (connect, pair) do not block other commands
- [ ] BlueZ errors come back in `error`
- [ ] `bt.remove` finds the adapter when it is not given
- [ ] `cargo build && cargo test -p splinter-services bluetooth::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:00.341Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.341Z -->

- 2026-12-17T02:54:00.412Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.412Z -->

<!-- docket:task-log:end -->
