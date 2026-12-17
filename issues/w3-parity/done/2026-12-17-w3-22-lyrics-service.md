---
id: w3-22-lyrics-service
title: W3-22 Lyrics service
status: wontfix
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W1-09](../w1-services/w1-09-mpris-service.md) MPRIS service; [W3-20](../w3-parity/w3-20-lyrics-sources-and-cache.md) Lyrics sources and cache; [W3-21](../w3-parity/w3-21-netease-lyrics-source.md) NetEase lyrics source

Port from:

- `../zig-shell/src/services/lyrics/service.zig` (`onMediaActive`, `onTrackChange`, `handle*`)

## Objective

Follow the active player and publish the current line.

Files:

- `crates/splinter-services/src/lyrics/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| lyrics | `lyrics.state`, `.candidates` | `lyrics.set_offset`, `.select_candidate` | S + blocking | ureq + rusqlite | 3 |

Owns: `lyrics.state`, `lyrics.candidates`, `lyrics.set_offset`, `lyrics.select_candidate`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: timing against player position and seeks
- Verify with: `cargo build && cargo test -p splinter-services lyrics::`, then a live-session run by Yago
- Escalate if: players report positions too coarse to follow. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-22-lyrics-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Track changes cancel the fetch in flight
- [ ] The next line is scheduled from the position, without ticking
- [ ] Offset and chosen candidate are remembered per track
- [ ] `cargo build && cargo test -p splinter-services lyrics::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:05.637Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.637Z -->

- 2026-12-17T02:54:05.691Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.691Z -->

- 2026-12-17T17:56:31.826Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.826Z -->

- 2026-12-17T18:32:01.239Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.239Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
