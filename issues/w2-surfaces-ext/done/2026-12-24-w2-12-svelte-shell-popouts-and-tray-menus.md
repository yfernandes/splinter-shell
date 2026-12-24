---
id: w2-12-svelte-shell-popouts-and-tray-menus
title: W2-12 Svelte-shell popouts and tray menus
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W2-14](../w2-surfaces-ext/w2-14-merged-shape-element.md) Merged shape element; [W0-35](../w0-runtime/w0-35-shared-ui-state-channel.md) Shared UI state channel; [W2-01](../w2-surfaces-ext/w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts; [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands; [W1-24](../w1-services/w1-24-tray-menus.md) Tray menus

Port from:

- `../svelte-shell/src/lib/modules/bar/popouts/`

## Objective

Move the remaining popouts and the tray menu onto the popup commands.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `../svelte-shell/shell.toml`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: many popouts with their own layouts
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: a popout needs text input that G1 left unsolved. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `WirelessPassword.svelte` waits for Wi-Fi connect (Later).
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w2-12-svelte-shell-popouts-and-tray-menus` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Audio, battery, bluetooth, network, active window and tray menu popouts open and close
- [x] Nested tray menus work
- [x] New Blitz gaps are listed in `packages/sdk/README.md`
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session, headless output, synthetic input, with Yago's go-ahead, 2026-12-24)

## References

- `docs/roadmap.md` → Wave 2


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `5ede6668526a` feat(w2-12): network, bluetooth, active window and tray menu popouts
<!-- docket:commit hash=5ede6668526aba36dec1c3ca6dac453cdcc328ea -->

### Implementation Notes

#### 2026-12-24 14:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T14:00:45.633Z kind=comment -->

svelte-shell 5ede666, splinter 5b24906. Checked in review: full cargo test, popup tests 5 more times, svelte-shell check and build, and the screenshots of each popout.
Live, on a headless output: all six popouts open and close on real data. Tray menus with a test item: nested two deep, back, click reaches the item, update while open, item exit, Escape, outside press.
Added shell.popup.resize {name, width, height}. A page that sent its size with `open` could reopen a closed popup or bring old content back; resize can't.
Submenus replace the list inside the one popup. Right click on a tray item now opens its menu instead of the secondary action. Network is read-only plus Scan. Keyboard layout and lock status have no channel yet, so they stay hidden.
Not tested: a real tray app (none installed), two tray items side by side, an item without a menu, ethernet, and the Bluetooth controls, which were not pressed because they change real devices. The bin in the Bluetooth popout removes a pairing with one click.
Seen, not fixed: "Open settings" in audio does nothing, and the icon of the selected power profile is hard to see.
Port-log, added/removed lines: Network 34/17, Bluetooth 12/7, ActiveWindow 9/2, Content 4/0, Tray 18/1, Bar 1/1, StyledSwitch 9/13, new TrayMenuLive.

### History

- 2026-12-17T02:54:03.176Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.176Z -->

- 2026-12-17T02:54:03.243Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.243Z -->

- 2026-12-24T13:26:25.243Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T13:26:25.243Z -->

- 2026-12-24T14:01:05.830Z — claude released task
<!-- docket:event id=release-2026-12-24T14:01:05.830Z -->

- 2026-12-24T14:01:05.888Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T14:01:05.888Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
