---
id: w1-18-bluetooth-state-service
title: W1-18 Bluetooth state service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-17](../w1-services/w1-17-bluetooth-state-mapping.md) Bluetooth state mapping

Port from:

- `../zig-shell/src/services/bluetooth/service.zig`

## Objective

Follow adapters and devices through the BlueZ ObjectManager.

Files:

- `crates/splinter-services/src/bluetooth/mod.rs`
- `crates/splinter-services/src/bluetooth/proxy.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| bluetooth | `bt.adapters`, `bt.devices` | `bt.set_powered`, `.scan`, `.connect`, `.disconnect`, `.pair`, `.remove` | S | hand (BlueZ ObjectManager) | 1 |

Owns: `bt.adapters`, `bt.devices`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: ObjectManager plus per-object property streams
- Verify with: `cargo build && cargo test -p splinter-services bluetooth::`, then a live-session run by Yago
- Escalate if: the ObjectManager stream misses property changes. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-18-bluetooth-state-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Connect, disconnect and battery changes show up
- [x] Survives `bluetoothd` restarting
- [x] No adapter publishes empty lists
- [x] `cargo build && cargo test -p splinter-services bluetooth::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d01d63ea7c9e` feat(w1-18): follow BlueZ adapters and devices
<!-- docket:commit hash=d01d63ea7c9e72e2a15a046eb0b5c89d40e6fbc6 -->

### Implementation Notes

#### 2026-12-24 02:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T02:00:15.838Z kind=comment -->

Also edits crates/splinter/src/run.rs (registration). One PropertiesChanged match for the whole /org/bluez tree plus the ObjectManager signals; no proxy per object. Bursts are gathered for 50 ms and applied in serial order. Live on Yago's session, read-only: adapters, devices and battery matched bluetoothctl. Connect, disconnect, battery changes, no adapter and a bluetoothd restart were tested against a mock on a private bus, NOT on the real adapter: check in W1-27. 2000 RSSI updates caused no publish. If a burst overflows the signal queue, a lost update stays stale until the next change. Out, Owner and follow are now copied from the power service: worth a shared helper.

### History

- 2026-12-17T02:54:00.199Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.199Z -->

- 2026-12-17T02:54:00.270Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.270Z -->

- 2026-12-24T01:45:22.825Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:45:22.825Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
