---
id: w1-23-tray-items
title: W1-23 Tray items
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-02](../w1-services/w1-02-schema-for-audio-media-notifications-and-tray.md) Schema for audio media notifications and tray; [W1-20](../w1-services/w1-20-icon-paths-and-pixmap-files.md) Icon paths and pixmap files

Port from:

- `../zig-shell/src/services/tray/service.zig`

## Objective

Host tray items through `system-tray` and activate them.

Files:

- `crates/splinter-services/src/tray/mod.rs`
- `crates/splinter-services/src/tray/items.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| tray | `tray.items`, `tray.menu` | `tray.activate`, `.menu.open`, `.menu.click` | S | system-tray | 1 |

Owns: `tray.items`, `tray.activate`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the crate owns its own state model, mapped to ours
- Verify with: `cargo build && cargo test -p splinter-services tray::`, then a live-session run by Yago
- Escalate if: the crate hides a field the payload needs. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- `system-tray` brings its own zbus 5; keep its types inside this module.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-23-tray-items` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Items present before startup and added later both appear
- [x] Icons are file paths
- [x] An app that exits loses its item
- [x] Primary and secondary activation work
- [x] `cargo build && cargo test -p splinter-services tray::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 01:51 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:51:57.032Z kind=comment -->

Beyond the file list: tray/client.rs, tray/proxy.rs, and crates/splinter/src/run.rs, where declared_services now takes the Env for the cache dir. The system-tray crate runs on its own thread, because it spawns tasks nothing can stop. Crate faults: it forgets an item's object path (we ask the watcher), keys items by bus name only (two items on one connection become one), and reads a pixmap's height as its width (only square icons come out right). Live on Yago's session beside noctalia's watcher, with test items: items before and after startup, app exit, both activations, a pixmap icon. No watcher, and a watcher going away, were tested on a private bus. After a watcher change, items return only if the app registers again. Not verified: a foreign watcher that restarts, and real tray apps (none were running).

### History

- 2026-12-17T02:54:00.919Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.919Z -->

- 2026-12-17T02:54:00.988Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.988Z -->

- 2026-12-24T01:28:01.538Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:28:01.538Z -->

<!-- docket:task-log:end -->
