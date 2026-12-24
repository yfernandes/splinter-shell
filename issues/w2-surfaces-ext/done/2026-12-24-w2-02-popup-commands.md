---
id: w2-02-popup-commands
title: W2-02 Popup commands
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui, ipc]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W2-01](../w2-surfaces-ext/w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts

Decided: [D-10](../decisions/done/2026-12-24-d-10-popup-protocol.md) `xdg_popup` without a grab, over a layer surface that catches presses outside.

Port from:

- `../zig-shell/src/services/popup/service.zig`

## Objective

Implement named popups with an anchor rectangle, on the protocol D-10 picks.

Files:

- `crates/splinter-ui/src/popup.rs`
- `crates/splinter-ipc/src/schema/shell.rs`

Spec rows from `docs/services.md`:

| Module | Events | Commands | Wave |
| --- | --- | --- | --- |
| popups | | `shell.popup.open`, `.close`, `.toggle` → reshaped by PORT-02 | 2 |

Owns: `shell.popup.open`, `shell.popup.close`, `shell.popup.toggle`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: grabs, dismissal and parent lifetime
- Verify with: `cargo test -p splinter-ui popup::`, then a live-session run by Yago
- Escalate if: the compositor dismisses popups in a way the UI cannot see. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-02-popup-commands` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The commands take a surface name from `shell.toml` and an anchor rect
- [x] Clicking outside closes the popup
- [x] A popup closes when its parent surface goes away
- [x] Opening an already open popup moves it
- [x] `cargo test -p splinter-ui popup::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session, real bar on eDP-1, with Yago's go-ahead, synthetic input, 2026-12-24)

## References

- `docs/services.md` → Shell runtime


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `4014589c5d2c` feat(w2-02): popup commands
<!-- docket:commit hash=4014589c5d2c819bd4c8cdc837083176d76cea15 -->

### Implementation Notes

#### 2026-12-24 13:26 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T13:26:11.847Z kind=comment -->

Splinter 4014589, svelte-shell d8b1af1. Replaces the W2-01 prototype; SPLINTER_POPUP is gone. Checked: full cargo test with master merged, popup tests 11 times by the agent and 5 in review, svelte-shell check and build.
Live on the real bar, Hyprland 0.57.2: one click switches icons, same icon closes, outside press closes, Escape closes and the window gets the keyboard back, typing works in a text field (test shell).
Keyboard: the popup's `keyboard` mode is applied to the parent's layer surface while it is open and its keys go to the popup. on_demand needs the pointer on the parent or popup first; exclusive gives it at once.
Limits: a press on the shell's own surfaces, such as an empty part of the bar, does not close the popup; no nested popups; from a parent that reserves no space, switching icons takes two clicks. Not tested: a real mouse and keyboard, fcitx5 in a popup, other compositors.
Edits beyond the list: app.rs, surface.rs, generated types and bundles, docs, svelte-shell.

### History

- 2026-12-17T02:54:01.784Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.784Z -->

- 2026-12-17T02:54:01.857Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:01.857Z -->

- 2026-12-24T12:56:22.014Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T12:56:22.014Z -->

- 2026-12-24T12:56:22.206Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T12:56:22.206Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
