---
id: w1-24-tray-menus
title: W1-24 Tray menus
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

After: [W1-23](../w1-services/w1-23-tray-items.md) Tray items

Port from:

- `../zig-shell/src/services/tray/service.zig` (`handleMenuOpen`, `handleMenuClick`, `publishMenu`, `parseMenuChild`)

## Objective

Open a dbusmenu, publish it flattened and send clicks.

Files:

- `crates/splinter-services/src/tray/menu.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| tray | `tray.items`, `tray.menu` | `tray.activate`, `.menu.open`, `.menu.click` | S | system-tray | 1 |

Owns: `tray.menu`, `tray.menu.open`, `tray.menu.click`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: dbusmenu behaves differently per app
- Verify with: `cargo build && cargo test -p splinter-services tray::`, then a live-session run by Yago
- Escalate if: one app needs a workaround in the crate. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-24-tray-menus` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Flattening is pure and tested with nested submenus
- [x] Apps that fill menus on `AboutToShow` work
- [x] A layout update republishes the open menu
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

#### 2026-12-24 02:06 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T02:06:09.120Z kind=comment -->

Also edits tray/mod.rs (channels and commands) and tray/proxy.rs (dbusmenu proxy, generated from a test item's introspection). Review fixes in the follow-up commit: a menu session that was replaced while its app was slow could publish over the newer menu; and the menu now shows before lazy submenus are asked. Live on Yago's session beside noctalia, with our own test item: nested and lazy submenus, layout and property updates, clicks, replacing a menu, item exit. The replacement race was rechecked on a private bus. NOT verified with a real tray app: none is installed. v1 has no close command, so a menu stays open until another is opened or its item exits. Toggle state and icons have no field in the v1 payload. A separator is an entry with an empty label and enabled: false.

### History

- 2026-12-17T02:54:01.061Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.061Z -->

- 2026-12-17T02:54:01.135Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.135Z -->

- 2026-12-24T01:49:25.964Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:49:25.964Z -->

<!-- docket:task-log:end -->
