---
id: w3-33-channel-parity-test
title: W3-33 Channel parity test
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, ipc, docs]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter; [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands; [W2-03](../w2-surfaces-ext/w2-03-edge-claim-command.md) Edge claim command

## Objective

Check that every Caelestia feature is covered by the core or possible as a plugin (D-13).

Files:

- `docs/coverage.md`
- `crates/splinter-ipc/tests/coverage.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: classifying each feature needs judgement; the test is a set comparison
- Verify with: `cargo test -p splinter-ipc --test coverage`
- Escalate if: a feature fits neither the core nor a plugin: report it, do not add a channel. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-33-channel-parity-test` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `docs/coverage.md` lists each service in `../svelte-shell/reference/shell/services/` and each zig-shell channel, as: core channel, possible plugin, or dropped with a reason
- [x] The test checks that every core channel named there exists in the registry
- [x] A "possible plugin" row names the existing tool or API it would use
- [x] `cargo test -p splinter-ipc --test coverage` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Core or plugin?
- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `043f9200e632` docs(w3-33): classify every Caelestia feature and test it against the registry
<!-- docket:commit hash=043f9200e632394d78fcb3c1743fc55133307016 -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.274Z kind=spp-scope -->

SPP planning update (docs/plugins.md). For possible-plugin rows identify an exec-accessible tool or supported SPP capability. Mark missing grants or host facilities explicitly. A typed internal channel alone does not imply plugin access. Keep the existing parity scope.

#### 2026-12-24 22:31 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:31:29.543Z kind=comment -->

11 open gaps are listed under Open in docs/coverage.md with recommendations; no channel was added. Waiting for Yago's call there: notification history across restarts and the static IPv4 editor. Additive fields recommended for follow-up tasks: CPU model name, all disks, special workspace and client fullscreen, media stop/play/pause and identity, notification urgency, network details. Plugin rows come from reading the host code; none of the named tools was run. The test also fails when a registered channel is missing from the page, or when a later or dropped one gets registered. Evidence: 7 tests, 10/10.

### History

- 2026-12-17T02:54:06.770Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.770Z -->

- 2026-12-17T02:54:06.822Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.822Z -->

- 2026-12-24T22:16:42.236Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:16:42.236Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
