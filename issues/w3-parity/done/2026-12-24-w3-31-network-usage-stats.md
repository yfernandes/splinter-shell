---
id: w3-31-network-usage-stats
title: W3-31 Network usage stats
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W1-14](../w1-services/w1-14-system-stats-service.md) System stats service; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter

Sources:

- New, no zig source
- `../zig-shell/docs/service-interface-map.md` → NetworkUsage.qml

## Objective

Publish download and upload rates while subscribed.

Files:

- `crates/splinter-services/src/sysstat/net.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| sysstat, new | `system.gpu`, `system.temps`, `system.net_usage` | | S | procfs, sysfs hwmon/drm | 3 |

Owns: `system.net_usage`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: small, but the interface choice needs judgement
- Verify with: `cargo build && cargo test -p splinter-services sysstat::`
- Escalate if: totals have to survive restarts. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-31-network-usage-stats` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Rates come from `procfs` counters and a passed-in clock, with tests
- [x] Counter resets and new interfaces do not give spikes
- [x] Loopback and virtual interfaces are left out
- [x] `cargo build && cargo test -p splinter-services sysstat::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `24d9c5648f51` feat(w3-31): add system.net_usage as the sysstat-net service
<!-- docket:commit hash=24d9c5648f51a9edfb770705837291754357f0e8 -->

### Implementation Notes

#### 2026-12-24 22:25 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:25:49.654Z kind=comment -->

Physical interfaces only: those with a sysfs device link. Rates use CLOCK_BOOTTIME, so the first window after a resume averages over the sleep. After a pause a new subscriber first gets the cached snapshot with old rates; the first fresh one follows two samples later. Live (hidden shell on Yago's session): loopback traffic left out, rates agree with its own totals. Not verified: suspend and resume, USB tethering, bonds, Wi-Fi P2P, a same-instant comparison of totals with /proc/net/dev. Beyond the file list: sysstat/mod.rs, splinter/src/run.rs instead of lib.rs, docs/services.md. Evidence: full workspace tests green on the merged tree, sysstat tests 10/10.

### History

- 2026-12-17T02:54:06.568Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.568Z -->

- 2026-12-17T02:54:06.619Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.619Z -->

- 2026-12-24T22:08:18.874Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:08:18.874Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
