---
id: w1-02-schema-for-audio-media-notifications-and-tray
title: W1-02 Schema for audio media notifications and tray
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c1, ipc]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Port from:

- `../zig-shell/src/core/ipc/schema.zig`

## Objective

Add the payload types and registrations for audio, mpris, notifications and tray.

Files:

- `crates/splinter-ipc/src/schema/{audio,media,notifications,tray}.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated)

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: copying a frozen reference into serde types
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: a payload cannot be written with the W0-03 conventions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `audio.streams` comes in wave 3. `audio.bars` and `audio.beat` left the core (D-13).
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-02-schema-for-audio-media-notifications-and-tray` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Every field, optional marker and string union matches the reference, under the W0-03 casing rule
- [x] One valid and one invalid payload test per channel
- [x] Types are regenerated and the SDK fixtures typecheck
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

Also part of this task on master: 39d62a4 93960af.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `242c7ab01a96` feat(w1-02): add audio, media, notification and tray payloads
<!-- docket:commit hash=242c7ab01a968734f556d7a02840f23279acfa93 -->

### Implementation Notes

#### 2026-12-17 21:57 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:57:30.120Z kind=needs-review -->

Commit 242c7ab on easy-tasks. Model: gemini-4-hydrogen-medium, 81 s, retries: 0.
My changes: doc comments only: volume is perceptual, not linear; close reasons; image kinds
Checked: 91 tests, clippy, fmt, every shape compared with the reference; mutation (fractional sink volume accepted) fails its test
Doubts: audio.sink.default keeps a whole-number percentage while other volumes are 0 to 1, as in zig-shell; kinds and reasons stay plain strings

### History

- 2026-12-17T02:53:58.058Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.058Z -->

- 2026-12-17T02:53:58.133Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.133Z -->

- 2026-12-17T21:55:27.970Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:55:27.970Z -->

- 2026-12-17T21:57:30.199Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:57:30.199Z -->

- 2026-12-17T21:57:30.254Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:57:30.254Z -->

- 2026-12-18T18:26:44.065Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.065Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
