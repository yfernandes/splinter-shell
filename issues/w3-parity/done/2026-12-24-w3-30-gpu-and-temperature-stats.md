---
id: w3-30-gpu-and-temperature-stats
title: W3-30 GPU and temperature stats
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
- `../zig-shell/docs/service-interface-map.md` → `Gpu`, `sensorslib`

## Objective

Read GPU load and temperatures from sysfs while subscribed.

Files:

- `crates/splinter-services/src/sysstat/gpu.rs`
- `crates/splinter-services/src/sysstat/temps.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| sysstat, new | `system.gpu`, `system.temps`, `system.net_usage` | | S | procfs, sysfs hwmon/drm | 3 |

Owns: `system.gpu`, `system.temps`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: sensor layouts differ per machine
- Verify with: `cargo build && cargo test -p splinter-services sysstat::`
- Escalate if: NVIDIA needs `nvidia-smi` or NVML. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-30-gpu-and-temperature-stats` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] amdgpu and generic hwmon are read from a root path, tested on a fake tree
- [x] Two GPUs: the one in use is chosen by a documented rule
- [x] No sensors: the payload says so and nothing fails
- [x] `cargo build && cargo test -p splinter-services sysstat::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `dfa7ca800737` feat(w3-30): GPU and temperature stats from sysfs
<!-- docket:commit hash=dfa7ca800737ccb96320f9b44b7914e9e1986353 -->

### Implementation Notes

#### 2026-12-24 22:08 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:08:09.557Z kind=comment -->

Own services sysstat-gpu and sysstat-temps, because a service watches all of its channels together. Live: amdgpu, k10temp and nvme sensors read in the sandbox; 0 reads without a subscriber. Not verified: a really suspended discrete GPU (fake tree only), whether NVMe temperature reads wake a sleeping drive. GPU name is null on most cards (no product_name in sysfs). Fixed a timing flaw in the disk probe test. Beyond the file list: sysstat/{mod,hwmon}.rs, splinter/src/run.rs instead of lib.rs. Commits dfa7ca8, e28eb6c.

### History

- 2026-12-17T02:54:06.463Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.463Z -->

- 2026-12-17T02:54:06.517Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.517Z -->

- 2026-12-24T20:35:41.937Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:35:41.937Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
