---
id: w0-31-minimal-example-shell
title: W0-31 Minimal example shell
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, sdk]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-10](../w0-runtime/w0-10-sdk-svelte-renderer-and-vite-preset.md) SDK Svelte renderer and Vite preset; [W0-13](../w0-runtime/w0-13-bus-bridge-in-the-js-host.md) Bus bridge in the JS host; [W0-16](../w0-runtime/w0-16-manifest-file-loading.md) Manifest file loading

## Objective

Write the smallest shell that loads, and use it in a test.

Files:

- `examples/minimal/shell.toml`
- `examples/minimal/src/`
- `examples/minimal/vite.config.ts`
- `crates/splinter/tests/minimal.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: it is the first time the SDK, preset and host meet
- Verify with: `cd examples/minimal && bun install && bun run build && cd ../.. && cargo test -p splinter --test minimal`
- Escalate if: the preset output does not load in QuickJS. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-31-minimal-example-shell` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] One bar showing `shell.monitors` through `store()`
- [x] Uses only public SDK imports
- [x] The test loads config and bundle offscreen and finds the rendered text, without a compositor
- [x] `cd examples/minimal && bun install && bun run build && cd ../.. && cargo test -p splinter --test minimal` passes

## References

- `docs/migration.md` → Dropped


## Notes

- From the implementation (2026-12-23, 87971b1, a167693):
  - Adds a public `splinter_ui::Headless` (mount a bundle in a Blitz document without a compositor, pump the bus, read text by selector) outside the file list; root `package.json` workspaces gain `examples/*`.
  - `dist/` is committed with a source hash as its first line, checked by the test, like the Svelte fixture. Any SDK or Svelte source change needs `bun run build` in `examples/minimal`; parallel branches will conflict on `dist/app.js`.
  - `splinter` has no lib target, so the test pulls in `src/config` with `#[path]` and the config unit tests run a second time under `--test minimal`.
  - Seen live on Yago's session: "Splinter  eDP-1 1920x1200".

## Task Log

<!-- docket:task-log:start -->

### Commits

- `87971b1d970d` feat(w0-31): minimal example shell and offscreen test
<!-- docket:commit hash=87971b1d970d223ae0130efe4f4ed023a284ed72 -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.359Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.359Z -->

- 2026-12-17T02:53:57.428Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.428Z -->

- 2026-12-23T21:28:53.717Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T21:28:53.717Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
