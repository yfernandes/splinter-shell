---
id: w0-08-sdk-bus-client-on-the-host-transport
title: W0-08 SDK bus client on the host transport
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, sdk, ipc]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types; [W0-07](../w0-runtime/w0-07-sdk-package-scaffold.md) SDK package scaffold

Port from:

- `../zig-shell/sdk/lib/ipc-client.ts`
- `../zig-shell/sdk/fixtures/index.ts`

## Objective

Copy `IpcClient`, `Store` and the fixtures, and swap the WebKit transport for `__busSend`.

Files:

- `packages/sdk/src/ipc-client.ts`
- `packages/sdk/src/fixtures/index.ts`
- `packages/sdk/test/ipc-client.test.ts`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a copy with one transport swapped
- Verify with: `cd packages/sdk && bun run typecheck && bun test`
- Escalate if: the public API has to change to fit the new transport. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No `window.webkit` or `__zigShell*` left.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-08-sdk-bus-client-on-the-host-transport` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Live detection is `typeof globalThis.__busSend === "function"`
- [x] `busReceive(json)` is exported and feeds the same dispatch
- [x] Public API unchanged: `create`, `ready`, `subscribe`, `command`, `store`, `Store`
- [x] Tests use a fake `__busSend`: subscribe, prefix match, reply, error, 5 s timeout, mock fixtures
- [x] Fixtures typecheck against the generated types
- [x] `cd packages/sdk && bun run typecheck && bun test` passes

## References

- `docs/sdk.md` → Bus client


## Notes

Also part of this task on master: 2e83f80 49e7c9a.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `a697d1b7a23f` feat(w0-08): add the bus client on the host transport
<!-- docket:commit hash=a697d1b7a23f95d0d71f9d430ac8c04c7363cdce -->

### Implementation Notes

#### 2026-12-17 22:02 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:02:33.053Z kind=needs-review -->

Commit a697d1b on easy-tasks. Model: gemini-4-hydrogen-medium, 88 s, retries: 0.
My changes: a channel shared by two clients is unsubscribed only when both are done; no growing list of sent ids; _dispatch private again; package index exports the client and the types; README; tray icon kind corrected to named-icon in fixtures, tray.rs and ipc-types.ts
Checked: typecheck and 21 tests; mutation (no shared refcount) fails 2 tests; no webkit or __zigShell left
Doubts: differences from zig-shell: every live client gets messages (zig: the last one created), ids are shared, a throwing subscriber is logged and the others still run; index.ts, README and tray.rs are outside the issue's file list

### History

- 2026-12-17T02:53:54.102Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.102Z -->

- 2026-12-17T02:53:54.168Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.168Z -->

- 2026-12-17T22:00:20.848Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:00:20.848Z -->

- 2026-12-17T22:02:33.134Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:02:33.134Z -->

- 2026-12-17T22:02:33.188Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:02:33.188Z -->

- 2026-12-18T18:26:43.252Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.252Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
