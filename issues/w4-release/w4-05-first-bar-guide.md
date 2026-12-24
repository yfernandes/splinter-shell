---
id: w4-05-first-bar-guide
title: W4-05 First bar guide
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, c2, live-session, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W4-04](../w4-release/w4-04-shell-template.md) Shell template

Port from:

- `../zig-shell/docs/first-bar.md`

## Objective

Port `first-bar.md` to the Svelte and TOML workflow.

Files:

- `docs/guide/first-bar.md`
- `docs/guide/first-bar/` (the finished code)

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the HTML workflow it describes is gone, so it is a rewrite
- Verify with: `cd docs/guide/first-bar && bun install && bun run typecheck && bun run build`, then a live-session run by Yago
- Escalate if: a step needs an undocumented API. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-05-first-bar-guide` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Goes from an empty directory to a bar with live workspaces
- [x] Every snippet comes from the finished code, which builds
- [x] Names the Blitz limits an author meets first
- [ ] `cd docs/guide/first-bar && bun install && bun run typecheck && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `docs/sdk.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 23:18 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T23:18:05.522Z kind=comment -->

Merged (9088bd8). scripts/check-guide.ts (in bun run test) proves every snippet against the finished code; test:pack typechecks and builds it against packed tarballs. Followed in the private sandbox from an empty directory, two outputs, clicks. The edits of steps 4 and 5 were not typed one by one, and the SPLINTER_DEV reload was only tested with the template, not with this guide. The bun install criterion waits for npm (W4-07); the guide has the workaround. Beyond the file list: scripts/, package.json, README link.

### History

- 2026-12-17T02:54:07.498Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.498Z -->

- 2026-12-17T02:54:07.546Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.546Z -->

- 2026-12-24T23:00:46.683Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T23:00:46.683Z -->

- 2026-12-24T23:18:05.579Z — claude released task
<!-- docket:event id=release-2026-12-24T23:18:05.579Z -->

- 2026-12-24T23:18:05.642Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T23:18:05.642Z -->

<!-- docket:task-log:end -->
