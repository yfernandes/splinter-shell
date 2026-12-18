---
id: w3-15-app-sorting-and-exec-parsing
title: W3-15 App sorting and exec parsing
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c1, services]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Pure half of the module; W3-16 wires it up.

Port from:

- `../zig-shell/src/services/apps/service.zig` (`globMatch`, `isFavourite`, `appLessThan`)
- `../zig-shell/src/services/apps/desktop_entry.zig` (`processExec`)

## Objective

Port favourite matching, sort order and Exec field codes.

Files:

- `crates/splinter-services/src/apps/sort.rs`
- `crates/splinter-services/src/apps/exec.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services apps::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- Desktop file parsing comes from `freedesktop-desktop-entry`; do not port `parse`.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-15-app-sorting-and-exec-parsing` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 3 `processExec` tests are ported
- [x] New tests cover wildcards and the order: favourites, launch count, name
- [x] Favourite patterns are a parameter
- [x] `cargo test -p splinter-services apps::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: 5f04717.

Codex review 2026-12-18 (5f04717): zig's unescape test was replaced by one showing backslashes pass through, since freedesktop-desktop-entry already unescapes Exec. The 3 tests are ported in spirit.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `39aede701979` feat(w3-15): port app sorting and Exec parsing
<!-- docket:commit hash=39aede701979fcb527453d49b627e652ed9f5700 -->

### Implementation Notes

#### 2026-12-17 22:11 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:11:09.295Z kind=needs-review -->

Commit 39aede7 on easy-tasks. Model: gemini-4-hydrogen-medium, 45 s, retries: 0.
My changes: none
Checked: 11 tests, clippy, fmt; mutations (no id tiebreak, wrong literal percent) fail
Doubts: Exec is unescaped to one string as in zig; quoting and splitting into arguments is for the launch task, which must not pass it to a shell unexamined

### History

- 2026-12-17T02:54:04.901Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.901Z -->

- 2026-12-17T02:54:04.958Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.958Z -->

- 2026-12-17T22:09:27.506Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:09:27.506Z -->

- 2026-12-17T22:11:09.376Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:11:09.376Z -->

- 2026-12-17T22:11:09.427Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:11:09.427Z -->

- 2026-12-18T18:26:45.321Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:45.321Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
