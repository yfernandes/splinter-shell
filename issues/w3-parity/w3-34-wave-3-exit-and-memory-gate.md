---
id: w3-34-wave-3-exit-and-memory-gate
title: W3-34 Wave 3 exit and memory gate
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, human, live-session, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-04](../w3-parity/w3-04-toplevels.md) Toplevels; [W3-05](../w3-parity/w3-05-idle-state.md) Idle state; [W3-06](../w3-parity/w3-06-idle-inhibitor.md) Idle inhibitor; [W3-07](../w3-parity/w3-07-screen-capture.md) Screen capture; [W3-12](../w3-parity/w3-12-polkit-agent.md) Polkit agent; [W3-14](../w3-parity/w3-14-greetd-service.md) Greetd service; [W3-16](../w3-parity/w3-16-app-index-and-launch.md) App index and launch; [W3-17](../w3-parity/w3-17-filesystem-service.md) Filesystem service; [W3-18](../w3-parity/w3-18-image-cache.md) Image cache; [W3-22](../w3-parity/w3-22-lyrics-service.md) Lyrics service; [W3-23](../w3-parity/w3-23-screen-recorder.md) Screen recorder; [W3-24](../w3-parity/w3-24-game-mode.md) Game mode; [W3-27](../w3-parity/w3-27-beat-detection.md) Beat detection; [W3-28](../w3-parity/w3-28-per-app-audio-streams.md) Per-app audio streams; [W3-29](../w3-parity/w3-29-hyprland-keyboards-and-options.md) Hyprland keyboards and options; [W3-30](../w3-parity/w3-30-gpu-and-temperature-stats.md) GPU and temperature stats; [W3-31](../w3-parity/w3-31-network-usage-stats.md) Network usage stats; [W3-32](../w3-parity/w3-32-svelte-shell-lock-screen.md) Svelte-shell lock screen; [W3-33](../w3-parity/w3-33-channel-parity-test.md) Channel parity test

## Objective

Check lock, polkit, greeter, capture and recording on real hardware, and run the memory gate.

Files:

- `metrics/runs/<machine>/w3/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: passwords, a greeter session and lock behaviour need a person
- Verify with: manual: `python3 metrics/scripts/run-memory.py run --machine <name>` on a release build
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.

## Acceptance Criteria

- [ ] Lock, unlock and killing the process while locked behave safely
- [ ] `pkexec` and a greetd login work
- [ ] The daily desktop runs on Splinter for a few days without zig-shell
- [ ] ≤ 230 MB PSS with 2 monitors on Vello CPU

## References

- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:06.870Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.870Z -->

- 2026-12-17T02:54:06.925Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:06.925Z -->

<!-- docket:task-log:end -->
