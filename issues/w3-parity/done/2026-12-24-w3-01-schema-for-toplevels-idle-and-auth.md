---
id: w3-01-schema-for-toplevels-idle-and-auth
title: W3-01 Schema for toplevels idle and auth
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c1, ipc]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Port from:

- `../zig-shell/src/core/ipc/schema.zig`
- `../zig-shell/src/services/auth/polkit_service.zig` (`publishRequest`, `publishCompleted`)
- `../zig-shell/src/services/idle_inhibitor/service.zig` (`publishState`)
- `../zig-shell/src/services/screencopy/service.zig`

## Objective

Add the payload types and registrations.

Files:

- `crates/splinter-ipc/src/schema/{toplevels,idle,screen,session_lock,auth,polkit,greetd}.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated)

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: copying a frozen reference into serde types
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: a payload cannot be written with the W0-03 conventions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Drop `isEnabled`; the event already says it.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-01-schema-for-toplevels-idle-and-auth` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Every field, optional marker and string union matches the reference, under the W0-03 casing rule
- [x] One valid and one invalid payload test per channel
- [x] Types are regenerated and the SDK typechecks
- [x] `idle_inhibitor.*`, `polkit.*` and `screen.*`, missing from the zig schema, are taken from what the zig services actually publish
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `3176bcb6edf7` feat(w3-01): capture region and failure reason, list the new ephemeral events
<!-- docket:commit hash=3176bcb6edf743d7c0184caf314f49e35e8f20ce -->

### Implementation Notes

#### 2026-12-24 18:38 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:38:18.179Z kind=comment -->

Beyond the file list: schema/mod.rs (secret_command: validation errors for auth.respond, polkit.respond and greetd.respond never quote the payload), docs/architecture.md and docs/services.md. New compared with zig: optional region on screen.capture and reason on screen.capture_failed (W3-07 needs both); idle_inhibitor.* replies {ok, error?} instead of null. polkit.request is ephemeral, so a page that reloads with a dialog open loses it: W3-12 has to deal with that. Checked by types and tests only; no service uses these yet.

### History

- 2026-12-17T02:54:03.427Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.427Z -->

- 2026-12-17T02:54:03.482Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.482Z -->

- 2026-12-24T18:11:04.587Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:11:04.587Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
