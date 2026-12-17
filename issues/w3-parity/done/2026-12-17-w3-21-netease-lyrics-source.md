---
id: w3-21-netease-lyrics-source
title: W3-21 NetEase lyrics source
status: wontfix
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W3-20](../w3-parity/w3-20-lyrics-sources-and-cache.md) Lyrics sources and cache

Owns no channels; W3-22 publishes.

Sources:

- New, no zig source (zig only has local files and LRCLIB)

## Objective

Add NetEase as the last lyrics source.

Files:

- `crates/splinter-services/src/lyrics/netease.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| lyrics | `lyrics.state`, `.candidates` | `lyrics.set_offset`, `.select_candidate` | S + blocking | ureq + rusqlite | 3 |

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: an unofficial API with no source to port
- Verify with: `cargo build && cargo test -p splinter-services lyrics::`
- Escalate if: the API needs encryption or a login. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-21-netease-lyrics-source` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Search and fetch parsing is tested on recorded responses
- [ ] Failure falls through silently to "no lyrics"
- [ ] Translated lines are dropped
- [ ] `cargo build && cargo test -p splinter-services lyrics::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:05.529Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.529Z -->

- 2026-12-17T02:54:05.581Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.581Z -->

- 2026-12-17T17:56:31.770Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.770Z -->

- 2026-12-17T18:32:01.182Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.182Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
