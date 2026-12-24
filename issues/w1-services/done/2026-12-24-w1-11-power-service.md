---
id: w1-11-power-service
title: W1-11 Power service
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-10](../w1-services/w1-10-power-state-mapping.md) Power state mapping

Port from:

- `../zig-shell/src/services/power/service.zig`

## Objective

Follow UPower and power-profiles-daemon, and set the profile.

Files:

- `crates/splinter-services/src/power/mod.rs`
- `crates/splinter-services/src/power/proxy.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| power | `power.battery`, `.profile` | `power.profile.set` | S | hand (UPower, power-profiles-daemon) | 1 |

Owns: `power.battery`, `power.profile`, `power.profile.set`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: two daemons, each optional
- Verify with: `cargo build && cargo test -p splinter-services power::`, then a live-session run by Yago
- Escalate if: property changes do not arrive for the display device. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-11-power-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Battery updates on plug, unplug and percentage change
- [x] The display device can change while running
- [x] Either daemon can be missing without affecting the other
- [x] Setting an unknown profile replies with an error
- [x] `cargo build && cargo test -p splinter-services power::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `e48644f04988` feat(w1-11): power service for UPower and power-profiles-daemon
<!-- docket:commit hash=e48644f049882a2af263e6283f01f4a742893bd5 -->

### Implementation Notes

#### 2026-12-24 01:28 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:28:00.574Z kind=comment -->

Edits beyond the file list: crates/splinter/src/run.rs (registration); futures-lite =2.7.0 (already in the lockfile) for StreamExt::next on zbus signals; zbus gains the `proxy` feature it was only getting through another crate. Proxies point at each daemon's unique name, so a missing daemon is never D-Bus activated. Live on Yago's session: values matched busctl, profile set to balanced and back to power-saver, an unknown profile was refused. Plug/unplug, percentage, a changing display device and missing, late or restarting daemons were tested on a private bus with mocks, NOT with real hardware: check plug and unplug in W1-27. powerprofilesctl is broken on this laptop (Python gi missing). Every property change UPower sends, EnergyRate included, wakes the services thread briefly.

### History

- 2026-12-17T02:53:59.202Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.202Z -->

- 2026-12-17T02:53:59.269Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.269Z -->

- 2026-12-24T00:57:51.131Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:57:51.131Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
