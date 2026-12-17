---
id: w0-07-sdk-package-scaffold
title: W0-07 SDK package scaffold
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, c1, sdk]
created_at: 2026-12-17
closed_at: null
---

## Context

Waits on open decision: [D-04](../decisions/d-04-sdk-package-name.md) SDK package name. Stays at `needs-info` until it closes.

Port from:

- `../zig-shell/sdk/package.json`
- `../blitz-spike/js/package.json`

## Objective

Create the npm package with its subpath exports and scripts, before any code lands in it.

Files:

- `sdk/package.json`
- `sdk/tsconfig.json`
- `sdk/bun.lock`
- `sdk/src/index.ts`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: mechanical package setup
- Verify with: `cd sdk && bun install && bun run typecheck`
- Escalate if: subpath exports do not resolve under both bun and Vite. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.

## Acceptance Criteria

- [ ] Exports `.`, `./fixtures`, `./dom` and `./svelte`, as in the `docs/sdk.md` table
- [ ] Scripts `typecheck` and `test` exist and pass on the empty package
- [ ] Dependency versions match `../svelte-shell/package.json` for svelte, vite and typescript
- [ ] `cd sdk && bun install && bun run typecheck` passes

## References

- `docs/sdk.md` → TypeScript SDK


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:53.958Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.958Z -->

- 2026-12-17T02:53:54.026Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:54.026Z -->

<!-- docket:task-log:end -->
