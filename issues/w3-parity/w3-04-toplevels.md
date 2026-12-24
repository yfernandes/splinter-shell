---
id: w3-04-toplevels
title: W3-04 Toplevels
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth

Port from:

- `../zig-shell/src/services/toplevels/toplevels.c`
- `../zig-shell/src/services/toplevels/service.zig`

## Objective

List windows through wlr-foreign-toplevel-management and act on them.

Files:

- `crates/splinter-ui/src/wayland/toplevels.rs`
- `crates/splinter-ui/src/app.rs` (bind the global)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| toplevels | `toplevels.list` | `toplevels.activate`, `.close`, `.set_maximized` | M | wayland-protocols-wlr | 3 |

Owns: `toplevels.list`, `toplevels.activate`, `toplevels.close`, `toplevels.set_maximized`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: handle lifetimes in Dispatch code
- Verify with: `cargo build && cargo test -p splinter-ui toplevels::`, then a live-session run by Yago
- Escalate if: the compositor sends a handle after `closed`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-04-toplevels` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Title, app id, state and parent changes are batched per `done`
- [ ] Ids stay stable for a window's lifetime
- [ ] The state reducer is pure and tested
- [ ] Compositor without the protocol: empty list, process keeps running
- [ ] `cargo build && cargo test -p splinter-ui toplevels::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/architecture.md` → Process and threads


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:03.764Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.764Z -->

- 2026-12-17T02:54:03.820Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.820Z -->

- 2026-12-24T18:47:55.209Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:47:55.209Z -->

<!-- docket:task-log:end -->
