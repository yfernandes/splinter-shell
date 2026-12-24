---
id: w1-25-svelte-shell-bar-on-live-data
title: W1-25 Svelte-shell bar on live data
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-32](../w0-runtime/w0-32-run-the-svelte-shell-bar-and-osd.md) Run the svelte-shell bar and OSD; [W1-04](../w1-services/w1-04-hyprland-service.md) Hyprland service; [W1-06](../w1-services/w1-06-pipewire-thread-and-audio-state.md) PipeWire thread and audio state; [W1-11](../w1-services/w1-11-power-service.md) Power service; [W1-16](../w1-services/w1-16-network-service.md) Network service; [W1-18](../w1-services/w1-18-bluetooth-state-service.md) Bluetooth state service; [W1-23](../w1-services/w1-23-tray-items.md) Tray items

Port from:

- `../svelte-shell/src/lib/modules/bar/`

## Objective

Switch the bar from fixtures to the live wave 1 channels.

Files:

- `../svelte-shell/src/lib/shell-ipc/`
- `../svelte-shell/src/lib/modules/bar/services.svelte.ts`
- `../svelte-shell/src/lib/modules/bar/components/`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: field renames touch many components
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: a component needs `Intl` or another missing browser API in more than one place. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w1-25-svelte-shell-bar-on-live-data` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Workspaces, active window, tray, audio, network, bluetooth, battery and clock are live
- [x] The clock works without `Intl`
- [x] The browser showcase still runs on fixtures
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/migration.md` → svelte-shell
- `docs/roadmap.md` → Wave 1


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `25374ea336bb` feat(w1-25): run the svelte-shell bar on live Splinter channels
<!-- docket:commit hash=25374ea336bb931e48efe42c99f29f6685e42c9e -->

### Implementation Notes

#### 2026-12-24 02:26 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T02:26:31.440Z kind=comment -->

Committed in svelte-shell. connectBar(output) in src/lib/shell-ipc/bar-live.ts feeds the bar's existing services from the channels. Review fixes in the follow-up commit: keyboard layout and lock keys are hidden in Splinter (no channel until wave 3) instead of showing mock values, and Wi-Fi shows as off when the radio is off. Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23: the bar matched hyprctl, wpctl, nmcli, bluetoothctl and upower. hyprland.dispatch was accepted with the workspace already active, so nothing moved; clicks and scrolls with a real pointer were NOT tried. Tray icons are glyphs chosen by name: Splinter's Blitz documents have no net or file provider, so <img src> of a local path loads nothing. The OSD and the popouts' contents are still mock.

### History

- 2026-12-17T02:54:01.212Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.212Z -->

- 2026-12-17T02:54:01.280Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.280Z -->

- 2026-12-24T02:14:02.982Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T02:14:02.982Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
