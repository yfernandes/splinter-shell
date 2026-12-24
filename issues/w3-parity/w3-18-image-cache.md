---
id: w3-18-image-cache
title: W3-18 Image cache
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Port from:

- `../zig-shell/src/services/image/service.zig`
- `../zig-shell/src/services/image/image_cache.c`

## Objective

Resize images in the background and answer with the cached path.

Files:

- `crates/splinter-services/src/image/mod.rs`
- `crates/splinter-services/src/image/key.rs`
- `crates/splinter-services/src/image/resize.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| image | `image.ready` | `image.cache`, `.cache_path_for` | blocking | image + fast_image_resize | 3 |

Owns: `image.ready`, `image.cache`, `image.cache_path_for`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: resize modes and a worker queue
- Verify with: `cargo build && cargo test -p splinter-services image::`
- Escalate if: wallpaper-sized images use too much memory. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-18-image-cache` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 4 tests (cache key, fill mode) are ported
- [x] Each fill mode gives the right size, tested on generated images
- [x] A hit answers without decoding
- [x] A bounded worker count; broken images do not stop the queue
- [x] A source changed on disk gets a new key
- [x] `cargo build && cargo test -p splinter-services image::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-21 20:03 UTC — comment — human

<!-- docket:note id=note-2026-12-21T20:03:35.990Z kind=comment -->

fs.changed and image.ready are ephemeral in the schema since 25da7e2: declare yours with Service::ephemeral. Not replayed to late subscribers, and nothing is published on them after a crash.

#### 2026-12-24 18:53 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:53:42.785Z kind=comment -->

Beyond the file list: run.rs (registration). Live, Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24 (hidden surface, temporary cache, generated images): two identical requests give one image.ready, a hit answers at once, touching the source gives a new key, a truncated PNG is logged and doesn't stop the queue, a missing file is queued:false. 7680x4320 to 1920x1080 peaks at 139 MB (PNG RGB) to 175 MB (RGBA) for the whole test process, debug build; two workers can run at once. Different from zig: PNG output instead of WebP, EXIF orientation is applied, the key includes the source's mtime. Gaps: nothing is ever deleted from the cache (zig didn't either), so it grows with every edited source, size and mode; a source that can't be decoded only logs, because the schema has no failure event.

### History

- 2026-12-17T02:54:05.221Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.221Z -->

- 2026-12-17T02:54:05.272Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.272Z -->

- 2026-12-24T18:11:04.959Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:11:04.959Z -->

<!-- docket:task-log:end -->
