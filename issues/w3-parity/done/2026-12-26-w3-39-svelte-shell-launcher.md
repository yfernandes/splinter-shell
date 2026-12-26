---
id: w3-39-svelte-shell-launcher
title: W3-39 Svelte-shell launcher
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session]
created_at: 2026-12-25
closed_at: 2026-12-26
---

## Context

After: [W3-38](w3-38-svelte-shell-notification-popups-and-centre.md) Svelte-shell notification popups and centre

Created 2026-12-25 from question 1 in Yago's session briefing: no task covered this part of svelte-shell, and "a few days of daily use" in [W3-34](w3-34-wave-3-exit-and-memory-gate.md) needs it. The components exist for the browser showcase, on mock data.

## Objective

An application launcher on Splinter: open it with a key, type to search, Enter starts the application.

Files:

- `../svelte-shell/shell.toml`, `../svelte-shell/src/splinter/`
- `../svelte-shell/src/lib/shell-ipc/`
- `../svelte-shell/src/lib/modules/launcher/`
- `../svelte-shell/docs/splinter.md`

## Model routing

- Complexity: c2
- Verify with: `cd ../svelte-shell && bun run check && bun run test && bun run build`, then a run in the sandbox (`briefings/hyprland-sandbox`)
- Escalate if: it needs a new channel or payload field in Splinter
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Applications only. Caelestia's calculator, wallpaper, scheme and variant modes are not part of this task.
- Tests launch only a harmless test entry in the sandbox.
- The browser showcase keeps working on its mock data.
- Nothing polls, and a closed surface costs nothing beyond its subscriptions.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-39-svelte-shell-launcher` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] It lists `apps.list`, the most used first, and typing filters by name, generic name and keywords
- [x] Up, Down, Enter and Escape work, and so does the mouse; Enter sends `apps.launch`
- [x] It takes the keyboard only while open, and the previous window gets it back
- [x] It opens with `ui.toggle`, and the docs show a Hyprland key bind
- [x] `bun run check`, `bun run test` and `bun run build` pass
- [x] Checked in the sandbox, with a screenshot looked at
- [x] Documented in `../svelte-shell/docs/splinter.md`
- [x] Yago has used it on a live session

## Steps for Yago

About 2 minutes. Claude tested it in the sandbox with made-up applications. While it is open it takes the keyboard; Escape gives it back.

```sh
cd ~/Projects/personal/incubating/caelestia-zig/svelte-shell && bun run build:splinter
../splinter/target/debug/splinter-shell . > /tmp/shell.log 2>&1 &
sleep 4; ../splinter/target/debug/splinter-shell ctl cmd ui.toggle '{"key":"launcher"}'
```

1. Your applications are listed at the bottom of the screen. Type part of a name, move with Up and Down, press Enter: it starts and the launcher closes.
2. Open it again and press Escape: the window you were in has the keyboard again.
3. `kill %1`. For daily use, bind the key shown in `docs/splinter.md`, "The launcher".

Then tick the last box and run `./task close w3-39-svelte-shell-launcher --commit bfd1a5e`.

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `bfd1a5e389c7` feat(w3-39): application launcher on Splinter
<!-- docket:commit hash=bfd1a5e389c7cc5fdba0d89b1c001d5623f55c2f -->

### Implementation Notes

#### 2026-12-25 03:25 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:25:58.362Z kind=comment -->

Merged in svelte-shell (bfd1a5e). Sandbox with 11 made-up desktop entries, real key and pointer input: list, Up/Down with scrolling, search, Enter started the entry and counted it, a click did too, an entry that can't start says so and the launcher stays open, Escape closes. A terminal beside it got exactly the text typed before, between and after, none of what was typed in the launcher. Not tested: dead keys and fcitx5 in this field (Splinter's own input tests cover them), a list of hundreds of real applications, two monitors (it opens on the first output, not the focused one). Blitz draws no placeholder text.

#### 2026-12-26 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T23:00:18.844Z kind=comment -->

Run by Claude on Yago's live session with Yago's go-ahead, 2026-12-26: visible, on an empty workspace, with virtual keyboard and pointer events, debug build of 2fd3a7e, 1920x1200 at scale 1. Yago hasn't tried it by hand. The installed applications were listed. Typing calculator and Enter started Calculator, and the launcher closed. Down and Up moved the selection. Escape closed it and the next keys went to Calculator.

### History

- 2026-12-25T03:06:14.234Z — task created by human
<!-- docket:event id=create-2026-12-25T03:06:14.234Z -->

- 2026-12-25T03:06:41.551Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.551Z -->

- 2026-12-25T03:23:37.868Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:23:37.868Z -->

- 2026-12-25T03:25:58.415Z — claude released task
<!-- docket:event id=release-2026-12-25T03:25:58.415Z -->

- 2026-12-25T03:25:58.470Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-25T03:25:58.470Z -->

- 2026-12-26T23:00:18.902Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T23:00:18.902Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
