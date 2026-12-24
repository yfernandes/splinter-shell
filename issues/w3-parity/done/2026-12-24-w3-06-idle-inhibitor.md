---
id: w3-06-idle-inhibitor
title: W3-06 Idle inhibitor
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth

Port from:

- `../zig-shell/src/services/idle_inhibitor/inhibitor.c`
- `../zig-shell/src/services/idle_inhibitor/service.zig`

## Objective

Hold an idle inhibitor on request.

Files:

- `crates/splinter-ui/src/wayland/idle_inhibitor.rs`
- `crates/splinter-ui/src/app.rs` (bind the global)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| idle_inhibitor | `idle_inhibitor.state` | `idle_inhibitor.enable`, `.disable`, `.toggle` | M | wayland-protocols (idle-inhibit) | 3 |

Owns: `idle_inhibitor.state`, `idle_inhibitor.enable`, `idle_inhibitor.disable`, `idle_inhibitor.toggle`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the inhibitor is tied to a visible surface
- Verify with: `cargo build && cargo test -p splinter-ui idle_inhibitor::`, then a live-session run by Yago
- Escalate if: the compositor ignores inhibitors on layer surfaces. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- No `isEnabled` command.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-06-idle-inhibitor` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Enable, disable and toggle publish the new state
- [x] The inhibitor uses the bar surface and moves if that surface goes away
- [x] `cargo build && cargo test -p splinter-ui idle_inhibitor::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/architecture.md` → Process and threads


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `36f6e786910c` feat(w3-06): idle inhibitor on the bar surface
<!-- docket:commit hash=36f6e786910cbfda413da41016cc3ab7fee42bde -->

### Implementation Notes

#### 2026-12-24 20:26 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T20:26:20.596Z kind=comment -->

Live on Hyprland 0.57.2: the inhibitor moves when its surface is hidden, parks when none is left, returns with the next one, and is destroyed before its surface. It really holds back idling, on a layer surface of a headless output: with 5 s and 15 s test timeouts (not committed) enabling it ended the idle state at once, 40 s passed without an idle event, and idle came 5 s and 15 s after disabling. That also closes the open point of W3-05. Differs from zig: idle_inhibitor.state says what the user asked for, so it stays enabled while no surface is visible and survives a page reload; zig reported whether the object existed. W3-10: Wayland::pump takes the list of mapped layer surfaces; a lock surface must stay out of it.

### History

- 2026-12-17T02:54:03.977Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.977Z -->

- 2026-12-17T02:54:04.028Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.028Z -->

- 2026-12-24T20:05:06.550Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:05:06.550Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
