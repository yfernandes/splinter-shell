---
id: w2-13-wave-2-exit-and-memory-gate
title: W2-13 Wave 2 exit and memory gate
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, human, live-session, docs]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W2-04](../w2-surfaces-ext/w2-04-session-actions-service.md) Session actions service; [W2-05](../w2-surfaces-ext/w2-05-do-not-disturb-and-clear.md) Do not disturb and clear; [W2-11](../w2-surfaces-ext/w2-11-hello-plugin-example.md) Hello plugin example; [W2-12](../w2-surfaces-ext/w2-12-svelte-shell-popouts-and-tray-menus.md) Svelte-shell popouts and tray menus

## Objective

Check popouts, session actions and a Python plugin on the live bus, and run the memory gate.

Files:

- `metrics/runs/<machine>/w2/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: suspend, popup grabs and long runs need the real desktop
- Verify with: manual: `python3 metrics/scripts/run-memory.py run --machine <name>` on a release build
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-13-wave-2-exit-and-memory-gate` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Bar popouts and tray menus work (Claude, on Yago's live session with Yago's go-ahead, 2026-12-24)
- [x] Panels merge smoothly with the merged shape element (Claude, on Yago's live session with Yago's go-ahead, 2026-12-24)
- [x] A Python plugin runs against the live bus (Claude, on Yago's live session with Yago's go-ahead, 2026-12-24)
- [x] Suspend and resume report `session.sleep` (Yago, 2026-12-24: sleeping false, sleeps 1)
- [x] ≤ 230 MB PSS with 2 monitors on Vello CPU (Claude, on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/roadmap.md` → Wave 2


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `6f95788e8c60` docs(w2-13): wave 2 memory gate on the laptop
<!-- docket:commit hash=6f95788e8c604a1eb66e16d4c308549eed84ac6c -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.222Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Use W2-11's Python SPP package for the existing live plugin gate. Record greeting, command round trip and restart behavior. Include the supervised child in memory accounting and report idle wakeups. Preserve all existing gate criteria. No Noctalia or Luau dependency.

#### 2026-12-24 14:26 UTC — comment — human

<!-- docket:note id=note-2026-12-24T14:26:57.184Z kind=comment -->

Gate run on the laptop: 102.8 MiB with the plugin, 0.82 wakeups/s. metrics/runs/laptop/w2/summary.md.
Left for Yago, one session for W2-13, W2-04 and W2-01:
1. In svelte-shell: `../splinter/target/release/splinter-shell .` (both are built; otherwise `cargo build --release` in splinter and `bun run build:splinter` here).
2. With a real mouse: speaker, battery, battery again; click a window with one open; Escape; the volume slider; a power profile; network, Bluetooth and window title. Right click a tray item if you have a tray app.
3. Suspend: `../splinter/target/release/splinter-shell ctl cmd session.suspend '{}'`, resume, then `... ctl get session.sleep`: sleeping false, sleeps one higher.
4. Last, with work saved: `... ctl cmd session.logout '{}'`. If Hyprland survives it, `uwsm stop`.
5. W2-01's port-log entry: copy it from its note into blitz-spike, or drop that criterion.

#### 2026-12-24 18:02 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T18:02:46.536Z kind=comment -->

Yago ran the bar, popouts and suspend/resume on the live session, 2026-12-24. All criteria met. Logout stays with W2-04 and the port log with W2-01.

### History

- 2026-12-17T02:54:03.304Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.304Z -->

- 2026-12-17T02:54:03.366Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:03.366Z -->

- 2026-12-24T18:02:46.613Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:02:46.613Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
