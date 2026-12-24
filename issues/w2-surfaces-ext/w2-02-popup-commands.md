---
id: w2-02-popup-commands
title: W2-02 Popup commands
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui, ipc]
created_at: 2026-12-17
closed_at: null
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

- [ ] The commands take a surface name from `shell.toml` and an anchor rect
- [ ] Clicking outside closes the popup
- [ ] A popup closes when its parent surface goes away
- [ ] Opening an already open popup moves it
- [ ] `cargo test -p splinter-ui popup::` passes
- [ ] Yago has run it on a live session

## References

- `docs/services.md` → Shell runtime


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:01.784Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.784Z -->

- 2026-12-17T02:54:01.857Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:01.857Z -->

- 2026-12-24T12:56:22.014Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T12:56:22.014Z -->

- 2026-12-24T12:56:22.206Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T12:56:22.206Z -->

<!-- docket:task-log:end -->
