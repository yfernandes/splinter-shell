---
id: w2-04-session-actions-service
title: W2-04 Session actions service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx

Sources:

- New module, no zig source
- `../zig-shell/docs/service-interface-map.md` → `logindmanager`

## Objective

Power off, reboot, suspend, hibernate and log out through logind, and report sleep and resume.

Files:

- `crates/splinter-services/src/session/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| session (new) | `session.sleep` (about to sleep / resumed) | `session.poweroff`, `.reboot`, `.suspend`, `.hibernate`, `.logout` | S | zbus_systemd login1 | 2 |

Owns: `session.sleep`, `session.poweroff`, `session.reboot`, `session.suspend`, `session.hibernate`, `session.logout`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the delay inhibitor has to be released and retaken
- Verify with: `cargo build && cargo test -p splinter-services session::`, then a live-session run by Yago
- Escalate if: logout does not end the session under the compositor in use. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- Use the `zbus_systemd` login1 proxy.
- Never call these commands from automated tests.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-04-session-actions-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Payload types are added to `crates/splinter-ipc/src/schema/session.rs`
- [x] `session.sleep` fires before sleep and after resume; a delay inhibitor gives the shell time to react
- [x] Denied or unsupported actions reply with the logind error
- [x] `cargo build && cargo test -p splinter-services session::` passes
- [x] Yago has run it on a live session (2026-12-24: suspend and resume; logout not run, accepted by Yago without it)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d1fb75821c5a` feat(w2-04): session service: sleep state and power actions through logind
<!-- docket:commit hash=d1fb75821c5ababbf1715e1821b76c10caccea57 -->

### Implementation Notes

#### 2026-12-24 03:21 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T03:21:27.270Z kind=comment -->

Merged to master (d1fb758); NOT closed, because only the shell start and the inhibitor were checked on the live session.
Left for Yago: (1) `splinter-shell ctl cmd session.logout '{}'` with work saved. It ends the login session through logind. Under greetd and uwsm, Hyprland runs in user units, so it may outlive the session; if it does, a uwsm stop is needed. (2) session.suspend and a resume: `ctl get session.sleep` should then say sleeping false, with sleeps one higher. (3) If you like, poweroff, reboot and hibernate.
Done against a mock logind on a private bus: all five commands, a denied and an unsupported action, sleep and resume events, the inhibitor released after about 1 s and taken again on resume, logind missing, late and restarted. The mock is in caelestia-zig/briefings/login1-mock. session.sleep is a cached state with a counter (sleeps), so a shell that was frozen or subscribed late can still tell that the machine slept.

#### 2026-12-24 18:02 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:02:46.430Z kind=comment -->

Yago ran session.suspend and resumed on the live session, 2026-12-24: session.sleep is sleeping false, sleeps 1. Left: session.logout (step 1 of the earlier note).

#### 2026-12-24 18:06 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:06:38.439Z kind=comment -->

Yago accepted this on 2026-12-24 after a live suspend and resume. session.logout was tested only against the mock logind, never on a real session: under uwsm, Hyprland may outlive it (then uwsm stop).

### History

- 2026-12-17T02:54:02.067Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.067Z -->

- 2026-12-17T02:54:02.137Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.137Z -->

- 2026-12-24T03:02:31.499Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T03:02:31.499Z -->

- 2026-12-24T03:21:30.078Z — claude released task
<!-- docket:event id=release-2026-12-24T03:21:30.078Z -->

- 2026-12-24T03:21:30.140Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T03:21:30.140Z -->

- 2026-12-24T18:06:38.641Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:06:38.641Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
