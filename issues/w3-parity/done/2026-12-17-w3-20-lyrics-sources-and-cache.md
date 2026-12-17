---
id: w3-20-lyrics-sources-and-cache
title: W3-20 Lyrics sources and cache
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

After: [W0-18](../../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-19](2026-12-17-w3-19-lrc-parser.md) LRC parser

Owns no channels; W3-22 publishes.

Port from:

- `../zig-shell/src/services/lyrics/service.zig` (`tryLocalLrc`, `tryLrclib*`, `parseLrclib*`, `buildUrl`)
- `../zig-shell/src/services/lyrics/db.c`

## Objective

Find lyrics in local files, then LRCLIB, with a disk cache and a per-track backend preference.

Files:

- `crates/splinter-services/src/lyrics/local.rs`
- `crates/splinter-services/src/lyrics/lrclib.rs`
- `crates/splinter-services/src/lyrics/db.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| lyrics | `lyrics.state`, `.candidates` | `lyrics.set_offset`, `.select_candidate` | S + blocking | ureq + rusqlite | 3 |

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: network, database and matching rules
- Verify with: `cargo build && cargo test -p splinter-services lyrics::`
- Escalate if: LRCLIB results need fuzzy matching beyond zig's. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-20-lyrics-sources-and-cache` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Response parsing is tested on recorded JSON; no test uses the network
- [ ] `ureq` and sqlite run in `spawn_blocking`, with a timeout
- [ ] Requests carry a generic user agent and only the track metadata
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

- 2026-12-17T02:54:05.427Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.427Z -->

- 2026-12-17T02:54:05.480Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.480Z -->

- 2026-12-17T17:56:31.722Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.722Z -->

- 2026-12-17T18:32:01.124Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.124Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
