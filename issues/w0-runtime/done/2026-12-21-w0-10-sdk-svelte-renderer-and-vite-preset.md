---
id: w0-10-sdk-svelte-renderer-and-vite-preset
title: W0-10 SDK Svelte renderer and Vite preset
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, sdk, ui]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-08](../w0-runtime/w0-08-sdk-bus-client-on-the-host-transport.md) SDK bus client on the host transport; [W0-09](../w0-runtime/w0-09-sdk-dom-host-environment.md) SDK DOM host environment

Port from:

- `../blitz-spike/js/src/renderer.ts`
- `../blitz-spike/js/vite.config.ts`
- `../blitz-spike/js/src/main.ts`

## Objective

Move the Svelte custom renderer into `@splinter-shell/svelte` and turn the spike Vite config into a reusable preset.

Files:

- `packages/svelte/src/renderer.ts`
- `packages/svelte/src/vite.ts`
- `packages/svelte/README.md`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the spike builds an IIFE, while `docs/sdk.md` asks for an ES module with host hooks
- Verify with: `cd packages/svelte && bun run typecheck && bun test`
- Escalate if: Svelte cannot resolve the custom renderer from inside a package. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-10-sdk-svelte-renderer-and-vite-preset` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] A shell gets a working build from a short `vite.config.ts` using the preset
- [x] The bundle is one ES module exporting `start`, `dispatch`, `runTimers`, `runFrame` and `busReceive`
- [x] No fixtures, patches or demo code come along
- [x] The README lists the Svelte features and Blitz gaps from `docs/sdk.md` → What authors give up
- [x] `cd packages/svelte && bun run typecheck && bun test` passes

## References

- `docs/sdk.md` → Shell entry contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `922fc85e755d` feat(w0-10): add the Svelte renderer and Vite preset
<!-- docket:commit hash=922fc85e755d0a79af48d2fc42490dc70522fb49 -->

### Implementation Notes

#### 2026-12-21 18:49 UTC — comment — human

<!-- docket:note id=note-2026-12-21T18:49:22.311Z kind=comment -->

From W0-11: its host tests use a plain TypeScript fixture that imitates Svelte's call patterns, so real Svelte on the splinter-ui host is untested. Cover it here. Also: docs/sdk.md shows dispatch exported by the SDK, but packages/sdk/src/dom exports only runTimers, runFrame, dispatchToWindow and errorText; dispatch belongs to this renderer. JsPage::new now refuses a bundle without dispatch, runTimers and runFrame.

#### 2026-12-21 20:43 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T20:43:48.986Z kind=comment -->

docs/sdk.md still needs updating: dispatch comes from @splinter-shell/svelte, and mountRoot is new. The test shell's bundle is about 216 kB unminified, by estimate 87% Svelte runtime.

### History

- 2026-12-17T02:53:54.379Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.379Z -->

- 2026-12-17T02:53:54.449Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.449Z -->

- 2026-12-21T20:09:07.382Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T20:09:07.382Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
