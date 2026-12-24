---
id: w2-05-do-not-disturb-and-clear
title: W2-05 Do not disturb and clear
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W1-22](../w1-services/w1-22-notifications-service.md) Notifications service

Sources:

- New, no zig source

## Objective

Add a do-not-disturb flag and clear-all to the notifications service.

Files:

- `crates/splinter-services/src/notifications/reducer.rs`
- `crates/splinter-services/src/notifications/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| notifications, new | `notifications.dnd` | `notifications.set_dnd`, `.clear` | S | | 2 |

Owns: `notifications.dnd`, `notifications.set_dnd`, `notifications.clear`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: new behaviour without a source
- Verify with: `cargo build && cargo test -p splinter-services notifications::`
- Escalate if: the shell needs rules per app or urgency. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- The specs do not say whether DND suppresses `notifications.posted`. Keep publishing it and let the shell decide; say so in the module docs.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-05-do-not-disturb-and-clear` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The flag and clear-all are in the reducer, with tests
- [x] Clearing emits a close for each notification
- [x] The flag survives a config reload
- [x] `cargo build && cargo test -p splinter-services notifications::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `baa63c02aa60` feat(w2-05): do not disturb flag and notifications.clear
<!-- docket:commit hash=baa63c02aa602377c8381bb1aa293bcf13c962f3 -->

### Implementation Notes

#### 2026-12-24 03:04 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T03:04:48.608Z kind=comment -->

Also edits crates/splinter-ipc/src/schema/notifications.rs, the generated SDK types, one fixture and two rebuilt bundles. DND doesn't hold back notifications.posted; the module docs say so. The flag survives a config reload (tried with ctl reload) and a restart of the service after a lost bus, but not a restart of the process. notifications.clear closes in id order as "dismissed" and signals each sender only; all senders share one 2 s limit, so a stuck client can't hold up the rest (from the code, not tried with a stuck client). When another daemon owns the name, set_dnd works and clear answers ok: false. Tested on a private bus with notify-send. Seen once, not from this change: ctl::tests::get_prints_the_first_event_compact_or_pretty failed, then passed on every rerun; its fake server may be sending a second event after the client has left.

### History

- 2026-12-17T02:54:02.208Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.208Z -->

- 2026-12-17T02:54:02.277Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.277Z -->

- 2026-12-24T02:45:05.389Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T02:45:05.389Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
