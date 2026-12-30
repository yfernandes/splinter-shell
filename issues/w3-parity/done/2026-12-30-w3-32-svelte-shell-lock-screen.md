---
id: w3-32-svelte-shell-lock-screen
title: W3-32 Svelte-shell lock screen
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [W3-10](../w3-parity/w3-10-session-lock.md) Session lock; [W1-26](../w1-services/w1-26-svelte-shell-dashboard-on-live-data.md) Svelte-shell dashboard on live data

Port from:

- `../svelte-shell/src/lib/modules/lock/`

## Objective

Run the lock screen on real PAM and session lock.

Files:

- `../svelte-shell/src/lib/modules/lock/`
- `../svelte-shell/shell.toml`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: password input and failure states on a secure surface
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: text input gaps from G1 affect the password field. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Keep a second TTY logged in while testing.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-32-svelte-shell-lock-screen` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `pam.svelte.ts` uses `auth.*` instead of the stub
- [x] Wrong password, retry and unlock work
- [x] Every monitor shows the lock surface
- [x] The browser showcase still works in mock mode
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24 in svelte-shell. Do W3-10 first: this repeats its lock test with the real lock screen, so it uses the same preparation, the same helper commands and the same "If you are stuck" list.

1. Do steps 1 and 2 of W3-10 (noctalia's idle actions off, both TTYs logged in). Use the release build: `cargo build --release` in `splinter/`, then `bun run build:splinter` in `svelte-shell/`.
2. On tty3, after pasting W3-10's helper commands, point them at this shell:
   ```sh
   B=~/Projects/personal/incubating/caelestia-zig/splinter/target/release/splinter-shell
   V=~/Projects/personal/incubating/caelestia-zig/svelte-shell
   D=$(mktemp -d); cp -r $V/dist $V/shell.toml $D/
   sed -i 's/^app_id = .*/app_id = "splinter-lock-test"/' $D/shell.toml
   ```
   Its bar shows up beside noctalia's while it runs.
3. Start it and lock it the way W3-10 does. Then, on the lock screen:
   - Type a few letters and press Escape: the dots go away.
   - One wrong password: "Incorrect password", the dots go away. Keys typed before that message are ignored.
   - The right password unlocks.
   - Look at the clock, battery, gauges and media title. No notification contents may show.
4. With a second monitor, if you have one at hand: both show the lock screen, and typing goes to one of them.
5. Finish as in W3-10: stop the shell and turn noctalia's idle actions on again.

Never more than two wrong passwords in total. Then tick the last box and run `./task close w3-32-svelte-shell-lock-screen --commit 35b4c54`.

## References

- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `35b4c54a7f35` feat(w3-32): run the lock screen on PAM and the session lock
<!-- docket:commit hash=35b4c54a7f35b034440473f6016235b56dc02dfe -->

### Implementation Notes

#### 2026-12-24 19:44 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:44:29.537Z kind=comment -->

From the W3-09 security review: never send an empty answer (PAM counts it as a failed attempt; the service refuses it too); begin the conversation when the user starts typing, not when the screen appears (it ends after 5 idle minutes); treat 'timed out', 'replaced by a newer conversation' and an 'unknown conversation' reply as the end and begin again.

#### 2026-12-24 20:40 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T20:40:22.933Z kind=comment -->

From the W3-10 security review, for the lock page: (1) ignore keys between submitting and auth.result (PAM waits 2 to 3 s after a wrong password; typing ahead would send a truncated second attempt, and three failures lock the account); (2) an auth.result ok:true doesn't always unlock (a conversation begun before the lock was confirmed is refused by design): reset the page instead of waiting forever; (3) accept input only after session.state locked:true; (4) Escape cancels and resets; (5) a page that calls close counts as crashed while locked; (6) nothing on the page should show notification contents or other private data. briefings/lock-manual/ has a small tested page with this flow, and briefings/hyprland-sandbox/ the private compositor for tests: never lock the real session.

#### 2026-12-24 22:50 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:50:25.858Z kind=comment -->

Merged in svelte-shell. Sandbox only, never the real session or a real password: wrong, retry, right, Escape, typing ahead, empty Enter, two outputs, an output added while locked, throwing widgets. Release build at 1280x720: 10 of 10 fast passwords unlocked at the first try, about 1% of a core while locked. The debug build redraws slowly and can lose keys: use the release build. Changed from the design: no wallpaper blur, no intro animation, no fingerprint; media title and controls show while locked; no notification contents or count; weather is still a fixture. Nothing in the UI locks yet except session.lock and shellIpc.setLocked(true); the launcher's Lock Screen action still calls loginctl.

#### 2026-12-30 02:46 UTC — comment — human

<!-- docket:note id=note-2026-12-30T02:46:10.461Z kind=comment -->

comment Yago ran it on the live session on 2026-12-29 (release build of 2fd3a7e, svelte-shell d43960a, one monitor) and reports that the lock screen worked as expected. The log agrees: locked, two conversations ended without a password check (as Escape does), one wrong password refused (one PAM failure in the system log), the right one accepted and the session unlocked 20 ms later, clean stop. faillock empty afterwards. Second monitor not tried.

### History

- 2026-12-17T02:54:06.669Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.669Z -->

- 2026-12-17T02:54:06.719Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.719Z -->

- 2026-12-24T22:00:30.082Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:00:30.082Z -->

- 2026-12-24T22:50:26.028Z — claude released task
<!-- docket:event id=release-2026-12-24T22:50:26.028Z -->

- 2026-12-24T22:50:26.090Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T22:50:26.090Z -->

- 2026-12-30T02:46:10.582Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T02:46:10.582Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
