---
id: w4-02-npm-package-contents
title: W4-02 NPM package contents
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, c1, sdk]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-10](../w0-runtime/w0-10-sdk-svelte-renderer-and-vite-preset.md) SDK Svelte renderer and Vite preset; [W0-31](../w0-runtime/w0-31-minimal-example-shell.md) Minimal example shell; [W4-01](../w4-release/w4-01-version-policy-check.md) Version policy check

Waits on open decision: [D-04](../decisions/d-04-sdk-package-name.md) SDK package name. Stays at `needs-info` until it closes.

## Objective

Make `sdk/` publishable and check what it ships.

Files:

- `sdk/package.json`
- `sdk/LICENSE`
- `sdk/README.md`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: packaging metadata with a dry run
- Verify with: `cd sdk && bun run build && npm pack --dry-run`
- Escalate if: the Vite preset cannot resolve its renderer from an installed package. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Do not publish; that is W4-07.

## Acceptance Criteria

- [ ] The four subpath exports ship built JS and type declarations
- [ ] No tests or fixtures sources beyond `./fixtures`
- [ ] `examples/minimal` builds against the packed tarball
- [ ] `cd sdk && bun run build && npm pack --dry-run` passes

## References

- `docs/sdk.md` → TypeScript SDK


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:07.189Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.189Z -->

- 2026-12-17T02:54:07.246Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:07.246Z -->

<!-- docket:task-log:end -->
