---
id: w0-09-sdk-dom-host-environment
title: W0-09 SDK DOM host environment
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, sdk, ui]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-07](../w0-runtime/w0-07-sdk-package-scaffold.md) SDK package scaffold

Port from:

- `../blitz-spike/js/src/host-env.ts`
- `../blitz-spike/js/src/host.d.ts`

## Objective

Move the host globals (timers, animation frames, window listeners) into `@splinter-shell/sdk/dom`.

Files:

- `packages/sdk/src/dom/host-env.ts`
- `packages/sdk/src/dom/host.d.ts`
- `packages/sdk/test/host-env.test.ts`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a copy with fake-host tests
- Verify with: `cd packages/sdk && bun run typecheck && bun test`
- Escalate if: a test needs the real QuickJS host. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-09-sdk-dom-host-environment` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `runTimers` and `runFrame` are exported for the host
- [x] Tests with fake `__now`, `__wake` and `__frame` cover timer order, clearing inside a callback, intervals and cancelled frames
- [x] `host.d.ts` also declares `__busSend`
- [x] `cd packages/sdk && bun run typecheck && bun test` passes

## References

- `docs/sdk.md` → DOM host API


## Notes

Also part of this task on master: bf7cdef.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `3dfdfd6cd107` feat(w0-09): add the DOM host environment to the sdk
<!-- docket:commit hash=3dfdfd6cd107befbf4be1dd286e7c9ad7c2ca2ad -->

### Implementation Notes

#### 2026-12-17 21:29 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:29:05.801Z kind=needs-review -->

Commit 3dfdfd6 on easy-tasks. Model: gemini-4-hydrogen-medium, 71 s, 0 retries. My fixes: none.
Checked: diff against blitz-spike (only comments changed), 9 tests, typecheck. Not skipping a cleared timer makes its test fail.
Outside "Files": src/dom/index.ts re-exports the module for the ./dom subpath.
Doubts: a 0 ms interval first fires after 0 ms and only then every 1 ms; kept from the source. The element facade in docs/sdk.md is not part of this issue.

### History

- 2026-12-17T02:53:54.241Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.241Z -->

- 2026-12-17T02:53:54.307Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.307Z -->

- 2026-12-17T21:25:12.395Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:25:12.395Z -->

- 2026-12-17T21:29:05.881Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:29:05.881Z -->

- 2026-12-17T21:29:05.933Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:29:05.933Z -->

- 2026-12-18T18:26:43.367Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.367Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
