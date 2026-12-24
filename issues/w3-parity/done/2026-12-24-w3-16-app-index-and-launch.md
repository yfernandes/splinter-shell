---
id: w3-16-app-index-and-launch
title: W3-16 App index and launch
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-20](../w1-services/w1-20-icon-paths-and-pixmap-files.md) Icon paths and pixmap files; [W3-15](../w3-parity/w3-15-app-sorting-and-exec-parsing.md) App sorting and exec parsing

Port from:

- `../zig-shell/src/services/apps/service.zig`
- `../zig-shell/src/services/apps/appdb_sqlite.c`

## Objective

List installed apps, launch them and count launches.

Files:

- `crates/splinter-services/src/apps/mod.rs`
- `crates/splinter-services/src/apps/db.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| apps | `apps.list` | `apps.launch` | S + blocking | freedesktop-desktop-entry, freedesktop-icons, rusqlite | 3 |

Owns: `apps.list`, `apps.launch`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: scanning, sqlite, watching and detaching in one module
- Verify with: `cargo build && cargo test -p splinter-services apps::`
- Escalate if: a full rescan is slow enough to notice. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- The specs do not name how the shell passes its favourite patterns. Accept them as a service option, empty by default, and ask before adding a command.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-16-app-index-and-launch` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `NoDisplay`, `Hidden` and user overrides of system entries are handled, with tests over a temporary directory
- [x] Installing or removing an app updates the list
- [x] Launched apps outlive the daemon
- [x] Counts are stored in `$XDG_STATE_HOME/<app_id>/`; sqlite runs in `spawn_blocking`
- [x] Icons are file paths (W1-20)
- [x] `cargo build && cargo test -p splinter-services apps::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `349b38542674` fix(w3-16): don't miss an install during the first scan, or a second missing directory
<!-- docket:commit hash=349b3854267405866d5c3bf78034ed6935dc8b31 -->

### Implementation Notes

#### 2026-12-24 18:47 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:47:48.454Z kind=comment -->

Beyond the file list: apps/launch.rs, scan.rs, watch.rs; run.rs (registration); libc in splinter-services. Live, Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24 (hidden surface, temporary XDG directories, one harmless entry): an entry added while running appears, launch works and counts, shell metacharacters stay plain arguments, and the app keeps running after the shell stops. Exec is split from the raw value and never given to a shell. Review fixes: an install during the first scan was missed, and only one of two missing directories with the same parent was watched. Different from zig: a user's Hidden copy hides the system entry, TryExec is honoured, ids keep .desktop. Caveats: Terminal=true entries reply ok:false because no terminal is configured; favourites are a service option with no shell.toml key; if the shell runs as a systemd unit with the default KillMode, stopping it kills launched apps.

### History

- 2026-12-17T02:54:05.009Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.009Z -->

- 2026-12-17T02:54:05.063Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.063Z -->

- 2026-12-24T18:11:04.707Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:11:04.707Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
