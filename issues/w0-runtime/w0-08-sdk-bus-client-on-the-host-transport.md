---
id: w0-08-sdk-bus-client-on-the-host-transport
title: W0-08 SDK bus client on the host transport
status: in-progress
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c1, sdk, ipc]
created_at: 2026-12-17
closed_at: null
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

- [ ] Live detection is `typeof globalThis.__busSend === "function"`
- [ ] `busReceive(json)` is exported and feeds the same dispatch
- [ ] Public API unchanged: `create`, `ready`, `subscribe`, `command`, `store`, `Store`
- [ ] Tests use a fake `__busSend`: subscribe, prefix match, reply, error, 5 s timeout, mock fixtures
- [ ] Fixtures typecheck against the generated types
- [ ] `cd packages/sdk && bun run typecheck && bun test` passes

## References

- `docs/sdk.md` → Bus client


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:54.102Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.102Z -->

- 2026-12-17T02:53:54.168Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.168Z -->

- 2026-12-17T22:00:20.848Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:00:20.848Z -->

<!-- docket:task-log:end -->
