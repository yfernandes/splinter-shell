---
id: w3-36-optional-confirmation-before-removing-a-bluetooth-pairing
title: W3-36 Optional confirmation before removing a Bluetooth pairing
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity]
created_at: 2026-12-24
closed_at: 2026-12-30
---

## Context

After: [W2-12](../w2-surfaces-ext/done/2026-12-24-w2-12-svelte-shell-popouts-and-tray-menus.md) Svelte-shell popouts and tray menus

The bin in the Bluetooth popout removes a pairing in one click. Yago wants to keep that as the default (2026-12-24), with a setting that asks first.

## Objective

Add a setting to svelte-shell that asks for confirmation before a Bluetooth pairing is removed. Off by default.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/Bluetooth.svelte`
- wherever svelte-shell keeps its live settings when this is picked up

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the live shell has no user setting like this yet, so where it lives has to be settled first
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run
- Escalate if: it needs a new Splinter config feature
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- With the setting off, one click removes the pairing, as now.
- Ask inside the popout, for example a second click on the same row. Nested popups are not supported.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-36-optional-confirmation-before-removing-a-bluetooth-pairing` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The setting exists, is documented and is off by default
- [x] Off: one click on the bin removes the pairing
- [x] On: the first click asks, and the pairing is removed only after confirming; it can be cancelled
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Checked on a live session

## Steps for Yago

About 2 minutes. Claude tested it in the sandbox against a mock BlueZ, not on your adapter.

1. `mkdir -p ~/.config/caelestia`, then add to `~/.config/caelestia/config.toml`:
   ```toml
   [settings.bluetooth]
   confirm_forget = true
   ```
2. Build and start svelte-shell (`bun run build:splinter`, then `../splinter/target/debug/splinter-shell .` in `svelte-shell/`) and click the Bluetooth icon.
3. Click the bin of a device: "Remove" and "Cancel" appear on that row. Cancel puts the row back. Remove unpairs it, so use a device you can pair again.
4. Without the setting, one click removes the pairing, as before.

Then tick the last box and run `./task close w3-36-optional-confirmation-before-removing-a-bluetooth-pairing --commit 7d12c2d`.

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `7d12c2d66210` feat(w3-36): optionally ask before removing a Bluetooth pairing
<!-- docket:commit hash=7d12c2d6621057b96df883fbfe0db5631b9e3f8a -->

### Implementation Notes

#### 2026-12-24 22:24 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:24:21.023Z kind=comment -->

Proposal, waiting for Yago's OK: keep svelte-shell's user settings in Splinter's existing [settings] table, no new mechanism. The default goes in svelte-shell's shell.toml ([settings.bluetooth] confirm_forget = false, with a comment); a user overrides it in ~/.config/caelestia/config.toml. Splinter merges the two, publishes config.settings and republishes it on reload (docs/config.md), so the popout reads it live. One small typed reader in svelte-shell with a default for missing or wrong values; the showcase uses the default. In the popout with the setting on: the first click turns the bin into Remove and Cancel on that row; it goes back when another row is clicked or the popout closes. Later settings, such as lock screen notification contents, would use the same table.

#### 2026-12-25 03:06 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:06:41.367Z kind=comment -->

Going ahead with the proposal on 2026-12-25: it was the recommended answer in the session briefing, and Yago told Claude to continue alone overnight. Yago did not answer the question itself, so this is easy to revisit: only the reader and the popout use it.

#### 2026-12-25 03:15 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:15:35.627Z kind=comment -->

Merged in svelte-shell (7d12c2d). Settings live in [settings], read by src/lib/settings.ts with defaults for missing or wrong values. Sandbox with the mock BlueZ and real clicks: off, one click removes; on, the first click asks, Cancel and another row's bin put the row back, Remove removes. Cancel sits where the bin was, so a double click doesn't remove. Not tested: a reload with the popout open.

#### 2026-12-30 03:20 UTC — comment — human

<!-- docket:note id=note-2026-12-30T03:20:40.468Z kind=comment -->

comment Yago ran it on the laptop's live session on 2026-12-30 with a real device (soundcore Sport X20; release build of 2fd3a7e, svelte-shell d43960a, own app_id and config.toml). On: the bin asked, Cancel put the row back, Remove unpaired it; bluetoothctl confirmed that only this device went. Then confirm_forget was set to false and applied with ctl reload in the running shell, with the popout not known to be open. Off: after pairing again, one click removed it, again only this device.

### History

- 2026-12-24T18:02:32.943Z — task created by human
<!-- docket:event id=create-2026-12-24T18:02:32.943Z -->

- 2026-12-24T18:02:46.378Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:02:46.378Z -->

- 2026-12-24T22:24:21.127Z — task triaged ready-for-agent -> needs-info
<!-- docket:event id=triage-2026-12-24T22:24:21.127Z -->

- 2026-12-25T03:06:41.415Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.415Z -->

- 2026-12-25T03:13:05.140Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:13:05.140Z -->

- 2026-12-25T03:15:35.677Z — claude released task
<!-- docket:event id=release-2026-12-25T03:15:35.677Z -->

- 2026-12-25T03:15:35.730Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-25T03:15:35.730Z -->

- 2026-12-30T03:20:40.613Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T03:20:40.613Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
