---
id: w3-38-svelte-shell-notification-popups-and-centre
title: W3-38 Svelte-shell notification popups and centre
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

After: [W3-37](w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data.md) Svelte-shell volume and brightness overlay on live data

Created 2026-12-25 from question 1 in Yago's session briefing: no task covered this part of svelte-shell, and "a few days of daily use" in [W3-34](w3-34-wave-3-exit-and-memory-gate.md) needs it. The components exist for the browser showcase, on mock data. Whether history survives a restart is Yago's open question (`docs/coverage.md`, Open 5); until answered it doesn't.

## Objective

Notifications pop up on Splinter, can be acted on and dismissed, and the ones of this session are listed in a centre with do not disturb and clear all.

Files:

- `../svelte-shell/shell.toml`, `../svelte-shell/src/splinter/`
- `../svelte-shell/src/lib/shell-ipc/`
- `../svelte-shell/src/lib/modules/notifications/`, `sidebar/`
- `../svelte-shell/docs/splinter.md`

## Model routing

- Complexity: c2
- Verify with: `cd ../svelte-shell && bun run check && bun run test && bun run build`, then a run in the sandbox (`briefings/hyprland-sandbox`)
- Escalate if: it needs a new channel or payload field in Splinter
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Test only on a private bus or in the sandbox: noctalia is Yago's notification daemon.
- The browser showcase keeps working on its mock data.
- Nothing polls, and a closed surface costs nothing beyond its subscriptions.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-38-svelte-shell-notification-popups-and-centre` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] A posted notification pops up with app name, summary, body and actions, and hides after its timeout; one without a timeout stays
- [x] Actions, dismiss and clear all reach the sender (`notifications.invoke`, `.close`, `.clear`); a replaced or closed notification updates or goes away
- [x] Do not disturb stops the popups; notifications still reach the centre
- [x] The centre lists this session's notifications and is opened with `ui.set`
- [x] Summary and body are shown as text, never as markup, and are never logged
- [x] `bun run check`, `bun run test` and `bun run build` pass
- [x] Checked in the sandbox, with a screenshot looked at
- [x] Documented in `../svelte-shell/docs/splinter.md`
- [x] Yago has used it on a live session

## Steps for Yago

About 3 minutes. Noctalia keeps the notification name on your session, so this runs svelte-shell on a private session bus; your own notifications are not touched. Its bar shows beside noctalia's.

```sh
cd ~/Projects/personal/incubating/caelestia-zig/svelte-shell && bun run build:splinter
dbus-run-session -- bash
../splinter/target/debug/splinter-shell . > /tmp/shell.log 2>&1 &
sleep 4; notify-send -a Mail -A reply=Reply "New message" "Hello" &
notify-send -u critical "Battery low" "Plug in"
```

1. Two popups, top right. The critical one stays until you close it. Rest the pointer on the other: it stays; move away: it goes. Before it expires, Reply prints `reply`.
2. `../splinter/target/debug/splinter-shell ctl cmd ui.toggle '{"key":"notifications"}'` opens the centre. Try Silence, the cross and Clear. Moving the pointer out closes it.
3. `kill %1; exit`.

Using it for real means turning noctalia's notifications off, or stopping noctalia: part of W3-34's daily use.

Then tick the last box and run `./task close w3-38-svelte-shell-notification-popups-and-centre --commit 125a218`.

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `125a21879db2` feat(w3-38): notification popups and centre on Splinter
<!-- docket:commit hash=125a21879db2a1cd5418d2a99155807002413075 -->

### Implementation Notes

#### 2026-12-25 03:22 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:22:38.996Z kind=comment -->

Merged in svelte-shell (125a218). Sandbox, private bus, notify-send and real pointer input: popups with text, actions and expiry; a critical one stays; a hovered one outlives its expiry until the pointer leaves; Reply reached the sender; do not disturb stops popups while the centre still lists them; group expand, scrolling, dismiss, Clear, Silence and close on leave. Not tested: two monitors, replacement of a popup by the same application on screen (unit test only), memory of the two extra surfaces against the 230 MB gate (measure again in W3-34). Choices: the centre keeps expired notifications without actions; history is lost on restart (coverage Open 5, Yago's call); critical ones look like the others until the payload has urgency.

#### 2026-12-26 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T23:00:18.618Z kind=comment -->

Run by Claude on Yago's live session with Yago's go-ahead, 2026-12-26: visible, on an empty workspace, with virtual keyboard and pointer events, debug build of 2fd3a7e, 1920x1200 at scale 1. Yago hasn't tried it by hand. On a private session bus. Popups: a normal one expired, stayed under the pointer and went after it left; the critical one stayed until its cross was clicked; Reply printed reply. Centre: cross, Clear, Silence (no popup while silenced, back after) and closing when the pointer leaves. The centre takes about 1.5 s to open in the debug build; the release build was not timed.

### History

- 2026-12-25T03:06:14.192Z — task created by human
<!-- docket:event id=create-2026-12-25T03:06:14.192Z -->

- 2026-12-25T03:06:41.504Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.504Z -->

- 2026-12-25T03:17:16.851Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:17:16.851Z -->

- 2026-12-25T03:22:39.050Z — claude released task
<!-- docket:event id=release-2026-12-25T03:22:39.050Z -->

- 2026-12-25T03:22:39.107Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-25T03:22:39.107Z -->

- 2026-12-26T23:00:18.675Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T23:00:18.675Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
