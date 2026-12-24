---
id: w1-16-network-service
title: W1-16 Network service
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-15](../w1-services/w1-15-network-state-mapping.md) Network state mapping

Port from:

- `../zig-shell/src/services/network/service.zig`

## Objective

Follow NetworkManager state, devices and access points, and trigger scans.

Files:

- `crates/splinter-services/src/network/mod.rs`
- `crates/splinter-services/src/network/proxy.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| network | `network.state`, `.devices`, `.wifi.aps` | `network.scan` | S | hand (NetworkManager proxies) | 1 |

Owns: `network.state`, `network.devices`, `network.wifi.aps`, `network.scan`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: many objects with their own signals
- Verify with: `cargo build && cargo test -p splinter-services network::`, then a live-session run by Yago
- Escalate if: per-access-point signals flood the bus. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- Read-only plus scan. Do not port `handleConnect` or `handleDisconnect`.
- Keep the state shape ready for connect (active connection per device).
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-16-network-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] State, devices and access points follow signals
- [x] Devices that appear later, such as a USB adapter, are picked up
- [x] `network.scan` without a device scans all Wi-Fi devices
- [x] Signal bursts are coalesced into one publish
- [x] `cargo build && cargo test -p splinter-services network::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `54327da1da39` feat(network): follow NetworkManager and scan Wi-Fi
<!-- docket:commit hash=54327da1da393b9f68deb99c5be8f7e96f717824 -->

### Implementation Notes

#### 2026-12-24 02:09 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T02:09:19.957Z kind=comment -->

Also edits crates/splinter/src/run.rs (registration). Review fix in the follow-up commit: a 10 s limit on the first GetManagedObjects read, so a hung NetworkManager is retried. One ObjectManager match and one PropertiesChanged match; no proxy per object. Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24: state, devices and access points matched nmcli, and a scan with no device worked. A late USB adapter, scan refusal, bursts and a NetworkManager restart were tested against a mock on a private bus, NOT on real hardware: check in W1-27. Idle: about 6 network.wifi.aps publishes a minute, all signal strength; a minimum delta would lower that and is Yago's call. network.scan takes the device's D-Bus path, not an interface name. More than 1024 queued signals would leave the state stale. Owner, follow and Out are now copied in power, bluetooth and network: worth a shared helper.

### History

- 2026-12-17T02:53:59.913Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.913Z -->

- 2026-12-17T02:53:59.989Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.989Z -->

- 2026-12-24T01:45:22.674Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:45:22.674Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
