---
id: w1-27-wave-1-exit-and-memory-gate
title: W1-27 Wave 1 exit and memory gate
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w1-services, human, live-session, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W1-07](../w1-services/w1-07-audio-commands.md) Audio commands; [W1-19](../w1-services/w1-19-bluetooth-commands.md) Bluetooth commands; [W1-22](../w1-services/w1-22-notifications-service.md) Notifications service; [W1-24](../w1-services/w1-24-tray-menus.md) Tray menus; [W1-26](../w1-services/w1-26-svelte-shell-dashboard-on-live-data.md) Svelte-shell dashboard on live data

## Objective

Check every wave 1 service on real hardware and repeat the memory and wakeup measurements with live data.

Files:

- `metrics/runs/<machine>/w1/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: real hardware: battery, Bluetooth, Wi-Fi, tray apps
- Verify with: manual: `python3 metrics/scripts/run-memory.py run --machine <name>` on a release build
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-27-wave-1-exit-and-memory-gate` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Bar and dashboard run on live data on desktop and laptop
- [ ] ≤ 230 MB PSS with 2 monitors on Vello CPU
- [ ] Idle wakeups near zero, compared with the spike
- [ ] Restarting Hyprland, PipeWire and `bluetoothd` recovers

## References

- `docs/roadmap.md` → Wave 1, Risks 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:01.489Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.489Z -->

- 2026-12-17T02:54:01.562Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:01.562Z -->

<!-- docket:task-log:end -->
