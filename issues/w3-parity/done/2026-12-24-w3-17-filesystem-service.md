---
id: w3-17-filesystem-service
title: W3-17 Filesystem service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Port from:

- `../zig-shell/src/services/filesystem/service.zig`

## Objective

List directories and watch them for changes.

Files:

- `crates/splinter-services/src/fs/mod.rs`
- `crates/splinter-services/src/fs/list.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| fs | `fs.changed` | `fs.list`, `.watch`, `.unwatch` | S | inotify | 3 |

Owns: `fs.changed`, `fs.list`, `fs.watch`, `fs.unwatch`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: recursive listing and watch bookkeeping
- Verify with: `cargo build && cargo test -p splinter-services fs::`
- Escalate if: listing a large tree blocks the services thread. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-17-filesystem-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 4 tests in `service.zig` are ported
- [x] Recursive listing, filter and MIME type match the reference
- [x] Watches are counted per path and debounced
- [x] Tests use a temporary directory
- [x] `cargo build && cargo test -p splinter-services fs::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `21c1e5bcec39` feat(w3-17): filesystem service (fs.list, fs.watch, fs.unwatch, fs.changed)
<!-- docket:commit hash=21c1e5bcec39dd54b17341efaf4fbb5f1246e6fb -->

### Implementation Notes

#### 2026-12-21 20:03 UTC — comment — human

<!-- docket:note id=note-2026-12-21T20:03:35.945Z kind=comment -->

fs.changed and image.ready are ephemeral in the schema since 25da7e2: declare yours with Service::ephemeral. Not replayed to late subscribers, and nothing is published on them after a crash.

#### 2026-12-24 18:43 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:43:45.735Z kind=comment -->

Beyond the file list: fs/watch.rs (inotify bookkeeping), run.rs (registration), dev/watcher.rs (read_events is pub(crate)). Live, Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24 (hidden surface, temp directory): recursive list with a symlink loop, images filter, burst of 5 files gives one fs.changed, two watches and one unwatch keep watching, second unwatch stops, missing path is ok:false, bad args are an error. 50,050 entries list in 0.3 to 0.6 s in a debug build. Limits: 100,000 entries, depth 64, 20 s; a cut-off list is only logged, since the reply has no field for it. Gaps: watches of a client that disconnects or a page that reloads stay counted (ServiceCtx doesn't report disconnects); inotify overflow is untested; ~ is not expanded, as in zig; mime_type is always null, as in zig.

### History

- 2026-12-17T02:54:05.115Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.115Z -->

- 2026-12-17T02:54:05.165Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.165Z -->

- 2026-12-24T18:11:04.830Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:11:04.830Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
