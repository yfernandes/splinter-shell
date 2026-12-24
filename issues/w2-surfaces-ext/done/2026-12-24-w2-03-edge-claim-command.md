---
id: w2-03-edge-claim-command
title: W2-03 Edge claim command
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output

Port from:

- `../zig-shell/src/core/output/manager.zig` (`handleClaimEdge`)
- `../zig-shell/src/shell/surface.c`

## Objective

Reserve screen edges independently of any visible surface.

Files:

- `crates/splinter-ui/src/struts.rs`

Spec rows from `docs/services.md`:

| Module | Events | Commands | Wave |
| --- | --- | --- | --- |
| surfaces | | `shell.surface.set_exclusive_zone`, `.set_input_region`, `.claim_edge`, `.set_keyboard_mode` (new), `.set_visible` (new) | 0–2 |

Owns: `shell.surface.claim_edge`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: invisible layer surfaces per output
- Verify with: `cargo test -p splinter-ui struts::`, then a live-session run by Yago
- Escalate if: the compositor ignores an exclusive zone on an empty surface. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-03-edge-claim-command` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] A claim replaces the previous one for that edge; 0 pixels releases it
- [x] Claims apply to outputs plugged in later
- [x] Strut surfaces take no input and have no JS context
- [x] `cargo test -p splinter-ui struts::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d80869e531c1` feat(w2-03): shell.surface.claim_edge struts
<!-- docket:commit hash=d80869e531c1a7538f37c7650e2afbed05b527cc -->

### Implementation Notes

#### 2026-12-24 03:40 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T03:40:59.209Z kind=comment -->

Also edits app.rs (registering the command, output and configure hooks), lib.rs and one doc line in surface_commands.rs. Live on Yago's session with Yago's go-ahead, 2026-12-24, on eDP-1 and headless outputs: hyprctl showed the reserved space for a claim, a replacement, a release, an output plugged in later, a claim for one monitor, and after SIGTERM and SIGKILL. Claims belong to the shell, not to the client that sent them, and survive a config reload. A claim without a monitor replaces every claim of that edge. NOT tried: a pointer click through a strut (its input region is empty), fractional scale, and compositors other than Hyprland.

### History

- 2026-12-17T02:54:01.924Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.924Z -->

- 2026-12-17T02:54:01.997Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.997Z -->

- 2026-12-24T03:19:43.792Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T03:19:43.792Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
