---
id: w3-07-screen-capture
title: W3-07 Screen capture
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui, services]
created_at: 2026-12-17
closed_at: 2026-12-26
---

## Context

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth

Port from:

- `../zig-shell/src/services/screencopy/screencopy.c`
- `../zig-shell/src/services/screencopy/service.zig`

## Objective

Capture an output or region to a file with `libwayshot`.

Files:

- `crates/splinter-ui/src/wayland/screencopy.rs`
- `crates/splinter-ui/src/app.rs` (bind the global)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| screencopy | `screen.captured`, `.capture_failed` | `screen.capture` | M | libwayshot | 3 |

Owns: `screen.captured`, `screen.capture_failed`, `screen.capture`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the crate opens its own connection, and encoding must not block frames
- Verify with: `cargo build && cargo test -p splinter-ui screencopy::`, then a live-session run by Yago
- Escalate if: `libwayshot` cannot run beside our connection: hand-rolling is then a c3 task. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-07-screen-capture` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Output and region captures match the zig args
- [x] The file is written off the main thread
- [x] Failures publish `screen.capture_failed` with a reason
- [x] Correct on a scaled output
- [x] `cargo build && cargo test -p splinter-ui screencopy::` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24. Claude tested it only in a private sandbox, because a capture shows your real screen. About 2 minutes, after `cargo build`.

```sh
B=~/Projects/personal/incubating/caelestia-zig/splinter/target/debug/splinter-shell
D=$(mktemp -d); echo 'export function start() {} export function dispatch() {}' > $D/app.js
printf 'app_id = "splinter-cap"\nui = "app.js"\nrenderer = "cpu"\n[surfaces.bar]\nlayer = "top"\nanchor = ["left", "right", "top"]\nheight = 24\nvisible = false\n' > $D/shell.toml
$B $D > $D/log 2>&1 &
sleep 2; $B ctl --app-id splinter-cap cmd screen.capture "{\"path\":\"$D/full.png\"}"
$B ctl --app-id splinter-cap cmd screen.capture "{\"path\":\"$D/part.png\",\"region\":{\"x\":0,\"y\":0,\"width\":400,\"height\":300}}"
sleep 2; xdg-open $D/full.png; xdg-open $D/part.png
```

1. `full.png` is the whole screen, sharp, with the right colours. `part.png` is its top left corner.
2. Clean up: `kill %1`, then delete the folder that `echo $D` prints.

Then tick the last box and run `./task close w3-07-screen-capture --commit dc94dc1`.

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/architecture.md` → Process and threads


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `dc94dc1650e7` feat(w3-07): screen capture through libwayshot
<!-- docket:commit hash=dc94dc1650e702a42d277d07144b179b3c1b0dfd -->

### Implementation Notes

#### 2026-12-24 22:50 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:50:25.797Z kind=comment -->

Merged. Tested only in the sandbox: full output, region, scale 1.5, 1.6 and 2, rotation, second output, cursor, two at once, shutdown during a capture. While locked, Hyprland returns the lock surface. Differs from zig: never overwrites, needs an absolute or ~/ path, at most 2 at once, and the default file is in XDG_RUNTIME_DIR (RAM; the caller deletes it). A capture without a frame fails after 15 s. Not verified: a compositor without the protocol, and what the DPMS test showed (the agent's second report was lost; the limit is covered by unit tests). Beyond the file list: app.rs, Cargo.toml, docs/services.md. Evidence: full workspace tests green on the merged tree, screencopy tests 10/10. Commits dc94dc1, 0ed4f6b.

#### 2026-12-26 22:52 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T22:52:21.391Z kind=comment -->

Run by Claude on Yago's live session, at Yago's request, 2026-12-26 (hidden surface, debug build of 2fd3a7e, 1920x1200 at scale 1). The full capture was identical to grim's, pixel for pixel, and the 400x300 region identical to its corner. Compared by program; nobody looked at the pictures, and they are deleted. The full capture took 2.6 s to write in the debug build: the ok reply means accepted, screen.captured means written, so the 'sleep 2' in the steps is too short there.

### History

- 2026-12-17T02:54:04.080Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.080Z -->

- 2026-12-17T02:54:04.129Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.129Z -->

- 2026-12-24T22:00:09.304Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:00:09.304Z -->

- 2026-12-24T22:50:25.911Z — claude released task
<!-- docket:event id=release-2026-12-24T22:50:25.911Z -->

- 2026-12-24T22:50:25.978Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T22:50:25.978Z -->

- 2026-12-26T22:52:21.460Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T22:52:21.460Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
