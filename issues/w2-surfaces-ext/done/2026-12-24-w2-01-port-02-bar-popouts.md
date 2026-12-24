---
id: w2-01-port-02-bar-popouts
title: W2-01 PORT-02 Bar popouts
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [G1-03](../g1-text-input/done/2026-12-17-g1-03-fcitx5-run-and-text-input-decision.md) Fcitx5 run and text input decision; [W1-25](../w1-services/w1-25-svelte-shell-bar-on-live-data.md) Svelte-shell bar on live data

Copied from blitz-spike PORT-02. Its result decides D-10.

Port from:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `../blitz-spike/docs/port-log.md`

## Objective

Port the bar popouts and find out which popup protocol works: `xdg_popup` on the layer surface, or a layer surface.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `crates/splinter-ui/src/popup.rs` (prototype)
- `../blitz-spike/docs/port-log.md` (porting changes)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: popup grabs, clipping and stacking are untested in Blitz
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: clipping needs a Blitz fix over a day. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Log changes in `../blitz-spike/docs/port-log.md`.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w2-01-port-02-bar-popouts` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] At least one popout opens from the bar and positions correctly
- [x] Clipping and stacking (`overflow`, `z-index`) work, or the gaps are recorded
- [x] Both protocols tried, with a short comparison written into D-10
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session (2026-12-24)

## References

- `../blitz-spike/tasks/issues/port/port-02-bar-popouts.md`
- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b3e986a3c927` docs(w2-01): name the third popup mode
<!-- docket:commit hash=b3e986a3c927f053fa10a92631845f3bbb390bb2 -->

### Implementation Notes

#### 2026-12-24 12:37 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:37:12.476Z kind=comment -->

Merged to master in both repositories (splinter 97361a9 and 03e7412, svelte-shell ec64db1 and b3e986a). Issue open for Yago. The popup is a prototype behind SPLINTER_POPUP; without it nothing is created and the bar icons open nothing, as before. W2-02 replaces it.
Audio and battery popouts run on live data. The comparison is a note on D-10.
Left for Yago, with real clicks (the agent's were synthetic): `cargo build --release` here, `bun run build` in ../svelte-shell, then from ../svelte-shell run `SPLINTER_POPUP=xdg-catcher ../splinter/target/release/splinter-shell .`, and again with xdg and layer. Click the speaker and battery icons, switch between them, click outside, drag the volume slider, try a power profile. With xdg: does switching take two clicks?
Port-log: blitz-spike is read-only for agents, so the entry is here instead. 2026-12-24, modules/bar/popouts/WirelessPassword.svelte, 3 of 121 lines, value + oninput because bind:value does not compile with a custom renderer. Popouts 3 of 1,198 lines (0.3%); whole bar 93 of 2,952 (3.2%), 99 with the live wiring in services.svelte.ts.
Not reliable: idle wakeups (0 to 5 per second in every mode, machine busy). Not tried: nested popups, keyboard in an ungrabbed popup.

#### 2026-12-24 13:26 UTC — comment — human

<!-- docket:note id=note-2026-12-24T13:26:11.904Z kind=comment -->

Superseded: ignore the SPLINTER_POPUP steps in the previous note. D-10 is decided and W2-02 replaced the prototype.
Left for Yago: (1) `cargo build --release` here, `bun run build` in ../svelte-shell, then from there `../splinter/target/release/splinter-shell .`. Click the speaker, then the battery, then the battery again; click a window with one open; press Escape; drag the volume slider and try a power profile. (2) Copy the port-log entry from the previous note into blitz-spike's port log, or drop that criterion.

#### 2026-12-24 18:02 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:02:46.484Z kind=comment -->

Yago ran it on the live session, 2026-12-24: popouts open, switching between icons, volume slider and power profile work. Left: the port-log entry only (copy it to blitz-spike or drop the criterion).

#### 2026-12-24 18:06 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:06:38.492Z kind=comment -->

Criterion 'Port-log totals updated' dropped by Yago, 2026-12-24: blitz-spike is due to be archived (W3-35) and the entry is in the first note here. Yago also confirmed the tray: left click activates, right click opens the menu.

### History

- 2026-12-17T02:54:01.634Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.634Z -->

- 2026-12-17T02:54:01.712Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.712Z -->

- 2026-12-24T11:24:44.927Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:44.927Z -->

- 2026-12-24T12:37:22.911Z — claude released task
<!-- docket:event id=release-2026-12-24T12:37:22.911Z -->

- 2026-12-24T12:37:22.968Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T12:37:22.968Z -->

- 2026-12-24T18:06:38.803Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:06:38.803Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
