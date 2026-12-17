---
id: w0-09-sdk-dom-host-environment
title: W0-09 SDK DOM host environment
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, c1, sdk, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-07](../w0-runtime/w0-07-sdk-package-scaffold.md) SDK package scaffold

Port from:

- `../blitz-spike/js/src/host-env.ts`
- `../blitz-spike/js/src/host.d.ts`

## Objective

Move the host globals (timers, animation frames, window listeners) into `@splinter/sdk/dom`.

Files:

- `sdk/src/dom/host-env.ts`
- `sdk/src/dom/host.d.ts`
- `sdk/test/host-env.test.ts`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a copy with fake-host tests
- Verify with: `cd sdk && bun run typecheck && bun test`
- Escalate if: a test needs the real QuickJS host. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.

## Acceptance Criteria

- [ ] `runTimers` and `runFrame` are exported for the host
- [ ] Tests with fake `__now`, `__wake` and `__frame` cover timer order, clearing inside a callback, intervals and cancelled frames
- [ ] `host.d.ts` also declares `__busSend`
- [ ] `cd sdk && bun run typecheck && bun test` passes

## References

- `docs/sdk.md` → DOM host API


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:54.241Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.241Z -->

- 2026-12-17T02:53:54.307Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.307Z -->

<!-- docket:task-log:end -->
