---
id: w4-04-shell-template
title: W4-04 Shell template
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c1, live-session, sdk, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-31](../w0-runtime/w0-31-minimal-example-shell.md) Minimal example shell; [W1-04](../w1-services/w1-04-hyprland-service.md) Hyprland service; [W1-07](../w1-services/w1-07-audio-commands.md) Audio commands

Port from:

- `examples/minimal/` (W0-31)

## Objective

Give authors a starting project.

Files:

- `templates/shell/`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: the minimal example with a config and a README
- Verify with: `cd templates/shell && bun install && bun run typecheck && bun run build`, then a live-session run by Yago
- Escalate if: the template needs something the published SDK lacks. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-04-shell-template` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] One bar with a clock, workspaces and volume
- [ ] Runs in a browser on fixtures and live in Splinter
- [ ] The README covers dev reload and installing the shell
- [ ] `cd templates/shell && bun install && bun run typecheck && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:07.400Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.400Z -->

- 2026-12-17T02:54:07.448Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.448Z -->

- 2026-12-24T22:34:56.656Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:34:56.656Z -->

<!-- docket:task-log:end -->
