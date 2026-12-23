---
id: w0-32-run-the-svelte-shell-bar-and-osd
title: W0-32 Run the svelte-shell bar and OSD
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, live-session, sdk, ui]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-10](../w0-runtime/w0-10-sdk-svelte-renderer-and-vite-preset.md) SDK Svelte renderer and Vite preset; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop; [W0-21](../w0-runtime/w0-21-monitors-channel.md) Monitors channel; [W0-22](../w0-runtime/w0-22-surface-control-commands.md) Surface control commands

Port from:

- `../blitz-spike/js/patches/`
- `../blitz-spike/docs/port-log.md`
- `../blitz-spike/js/src/bar.css`

## Objective

Move svelte-shell's bar and OSD onto the SDK and a `shell.toml`.

Files:

- `../svelte-shell/shell.toml`
- `../svelte-shell/` (Blitz build config, entry file, the patched components)

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the spike patches have to become source changes without breaking the browser showcase
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: a component needs a Blitz fix the spike did not need. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w0-32-run-the-svelte-shell-bar-and-osd` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `$lib/sdk` is replaced by the workspace-linked SDK
- [x] The seven patches in `../blitz-spike/js/patches` are folded into the source
- [x] Bar and OSD run on every monitor with live `shell.monitors` and fixtures for the rest
- [x] The browser showcase still works in mock mode (checked in headless Chromium, 2026-12-23: `/shell` renders bar, clock and controls; "Show OSD" opens the OSD sliders)
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23, eDP-1 plus a headless second output)

## References

- `docs/migration.md` → svelte-shell
- `docs/roadmap.md` → Wave 0


## Notes

- From the implementation (2026-12-23, svelte-shell branch `w0-32-splinter-bar-osd` at 80564ed, not merged):
  - Merged into svelte-shell master as c629a67 (the leftover working-tree edits were committed first as 3ee9228 and a177e60). svelte-shell has no git remote, so it isn't pushed.
  - Verified: `bun run check` (0 errors) and `bun run build` pass; bar and OSD seen live on eDP-1 (OSD toggled with `ctl cmd ui.set`). One early run showed no OSD after `ui.set`, unexplained; two later runs worked.
  - Second monitor verified with a headless output: bar 48x540 and OSD 68x404 on it, both gone after removal. Browser showcase verified in headless Chromium (WebGL2 is unavailable there, so the blob renderer was off).
  - Splinter gaps found: no `network.connect`/`disconnect`, no `session.*`, no `hyprland.focus` (uses `hyprland.dispatch`), no manifest way to declare an element input region, the Vite preset doesn't emit fonts.
  - The SDK is linked with `link:../splinter/packages/*`; a worktree needs a `splinter` symlink beside it.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `80564edbe2e3` feat(w0-32): run the bar and OSD on Splinter
<!-- docket:commit hash=80564edbe2e3ca21d9fce9ac4d883371d0ff2352 -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.503Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.503Z -->

- 2026-12-17T02:53:57.566Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.566Z -->

- 2026-12-23T21:28:53.906Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T21:28:53.906Z -->

- 2026-12-23T22:42:49.513Z — claude released task
<!-- docket:event id=release-2026-12-23T22:42:49.513Z -->

- 2026-12-23T22:42:49.586Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-23T22:42:49.586Z -->

- 2026-12-23T23:42:39.241Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T23:42:39.241Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
