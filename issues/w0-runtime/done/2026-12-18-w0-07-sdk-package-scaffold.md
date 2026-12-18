---
id: w0-07-sdk-package-scaffold
title: W0-07 SDK package scaffold
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, sdk]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

Decided 2026-12-17, see `docs/roadmap.md`: [D-04](../decisions/done/2026-12-17-d-04-sdk-package-name.md) SDK package name.

Port from:

- `../zig-shell/sdk/package.json`
- `../blitz-spike/js/package.json`

## Objective

Create the bun workspace with `@splinter-shell/sdk` and `@splinter-shell/svelte`, their exports and scripts, before any code lands in them (D-04).

Files:

- `packages/sdk/package.json`
- `packages/sdk/tsconfig.json`
- `packages/svelte/package.json`, `tsconfig.json` and `src/index.ts`
- `package.json` (private workspace root) and `bun.lock`
- `packages/sdk/src/index.ts`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: mechanical package setup
- Verify with: `bun install && bun run typecheck`
- Escalate if: subpath exports do not resolve under both bun and Vite. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-07-sdk-package-scaffold` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `@splinter-shell/sdk` exports `.`, `./fixtures` and `./dom`, and has no UI framework dependency
- [x] `@splinter-shell/svelte` exports `.` and `./vite`, with `@splinter-shell/sdk` and `svelte` as peer dependencies
- [x] Scripts `typecheck` and `test` exist in each package and at the root, where they cover both, and pass in both empty packages
- [x] Dependency versions match `../svelte-shell/package.json` for svelte, vite and typescript
- [x] `bun install && bun run typecheck` passes

## References

- `docs/sdk.md` → TypeScript SDK


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b049db1b9fc5` feat(w0-07): add the bun workspace with the sdk and svelte packages
<!-- docket:commit hash=b049db1b9fc50a81db86962c9db1c504286d1070 -->

### Implementation Notes

#### 2026-12-17 21:25 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:25:12.215Z kind=needs-review -->

Commit b049db1 on easy-tasks. Model: gemini-4-hydrogen-medium, 43 s, 0 retries. My fixes: none.
Checked: all files, frozen install, typecheck, test, and a probe importing all five entry points under bun and a Vite build.
Outside "Files": placeholder src/fixtures/index.ts, src/dom/index.ts and svelte src/vite.ts, so the exports resolve.
Doubts: tsc skips test/ folders, because bun:test types need @types/bun (new dependency).

### History

- 2026-12-17T02:53:53.958Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.958Z -->

- 2026-12-17T02:53:54.026Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:54.026Z -->

- 2026-12-17T18:19:32.145Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.145Z -->

- 2026-12-17T21:23:32.818Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:23:32.818Z -->

- 2026-12-17T21:25:12.291Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:25:12.291Z -->

- 2026-12-17T21:25:12.343Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:25:12.343Z -->

- 2026-12-18T18:26:27.388Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:27.388Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
