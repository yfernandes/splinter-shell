---
id: w4-04-shell-template
title: W4-04 Shell template
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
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

- [x] One bar with a clock, workspaces and volume
- [x] Runs in a browser on fixtures and live in Splinter
- [x] The README covers dev reload and installing the shell
- [ ] `cd templates/shell && bun install && bun run typecheck && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T23:00:35.576Z kind=comment -->

Merged. Ran live in the private sandbox (scale 1 and 1.5, two outputs, clicks, wheel, mute, dev reload, 12h setting, without Hyprland and PipeWire) and in a browser on fixtures. Real audio hardware not tested. The bun install criterion can't pass before W4-07 publishes the packages; test:pack does the same steps with packed tarballs. The sudo install lines and the Hyprland autostart snippet were not run. Live loop runs through package scripts without npx; a machine with only Bun was not tested. Installed shells are only searched in XDG_DATA_DIRS, not ~/.local/share. Commit dcd759d.

### History

- 2026-12-17T02:54:07.400Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.400Z -->

- 2026-12-17T02:54:07.448Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.448Z -->

- 2026-12-24T22:34:56.656Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:34:56.656Z -->

- 2026-12-24T23:00:35.682Z — claude released task
<!-- docket:event id=release-2026-12-24T23:00:35.682Z -->

- 2026-12-24T23:00:35.776Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T23:00:35.776Z -->

<!-- docket:task-log:end -->
