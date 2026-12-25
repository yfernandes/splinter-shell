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

After: [W3-04](../w3-parity/w3-04-toplevels.md) Toplevels; [W3-05](../w3-parity/w3-05-idle-state.md) Idle state; [W3-06](../w3-parity/w3-06-idle-inhibitor.md) Idle inhibitor; [W3-07](../w3-parity/w3-07-screen-capture.md) Screen capture; [W3-12](../w3-parity/w3-12-polkit-agent.md) Polkit agent; [W3-14](../w3-parity/w3-14-greetd-service.md) Greetd service; [W3-16](../w3-parity/w3-16-app-index-and-launch.md) App index and launch; [W3-17](../w3-parity/w3-17-filesystem-service.md) Filesystem service; [W3-18](../w3-parity/w3-18-image-cache.md) Image cache; [W3-28](../w3-parity/w3-28-per-app-audio-streams.md) Per-app audio streams; [W3-29](../w3-parity/w3-29-hyprland-keyboards-and-options.md) Hyprland keyboards and options; [W3-30](../w3-parity/w3-30-gpu-and-temperature-stats.md) GPU and temperature stats; [W3-31](../w3-parity/w3-31-network-usage-stats.md) Network usage stats; [W3-32](../w3-parity/w3-32-svelte-shell-lock-screen.md) Svelte-shell lock screen; [W3-33](../w3-parity/w3-33-channel-parity-test.md) Channel parity test

## Objective

Check lock, polkit, greeter and screen capture on real hardware, and run the memory gate.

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
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-34-wave-3-exit-and-memory-gate` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Lock, unlock and killing the process while locked behave safely
- [ ] `pkexec` and a greetd login work
- [ ] The daily desktop runs on Splinter for a few days without zig-shell
- [x] ≤ 230 MB PSS with 2 monitors on Vello CPU

## Steps for Yago

Do the steps in W3-09, W3-12, W3-10 and W3-32 first: they cover lock, unlock, killing the process while locked, and `pkexec`. Two things remain.

### greetd login (about 5 minutes)

This runs a **second** greetd on tty8, so your real login manager and its config stay as they are. The page is a bare test page; svelte-shell has no greeter. After the login it only shows who you are for 20 seconds, no second desktop. Claude tried all of it in a sandbox with a fake greetd, not with the real one. One wrong password at most: it counts for your account.

1. Save your work. Note your desktop's TTY: `echo $XDG_VTNR`. Ctrl+Alt+F<that number> brings you back at any time.
2. ```sh
   ~/Projects/personal/incubating/caelestia-zig/briefings/greeter-manual/prepare.sh
   sudo systemd-run --unit=splinter-greeter-test -p RuntimeMaxSec=300 greetd --config /var/tmp/splinter-greeter/greetd.toml
   ```
   The screen switches to tty8 and shows "User name, then Enter". The test ends by itself after 5 minutes.
3. Type your user name, Enter, a wrong password, Enter: "Failed", and the user name question again.
4. User name and the right password: "Logged in through Splinter as: ..." with your user. After 20 seconds the greeter is back.
5. Return to your desktop with Ctrl+Alt+F<number>, then:
   ```sh
   sudo systemctl stop splinter-greeter-test
   sudo rm -r /var/tmp/splinter-greeter /tmp/splinter-greeter-*.log
   faillock --user "$USER"
   ```
   If the page never appeared, look at `/tmp/splinter-greeter-*.log` and `journalctl -u splinter-greeter-test` before deleting.

### A few days of daily use

Run svelte-shell on Splinter instead of zig-shell with the release build: `~/Projects/personal/incubating/caelestia-zig/splinter/target/release/splinter-shell ~/Projects/personal/incubating/caelestia-zig/svelte-shell`. The volume and brightness overlay, notifications, launcher and Bluetooth confirmation were added on 2026-12-25; do the short checks in W3-37, W3-38, W3-39 and W3-36 first. Turn noctalia's notifications off, since it keeps the notification name while it runs. Not ported: the greeter. svelte-shell has three more surfaces than when the memory gate passed, so measure memory again. The lock screen exists, but no button or key opens it yet.

## References

- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 23:19 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T23:19:07.516Z kind=comment -->

Memory gate passed: 114 MiB with 2 monitors (limit 230), 0.83 wakeups/s. The run was disturbed by swapping after 8 minutes, see metrics/runs/laptop/w3/summary.md. Left for Yago: the steps above. Daily use is limited by parts of svelte-shell that are not ported and have no task.

#### 2026-12-25 03:33 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:33:51.712Z kind=comment -->

Memory after the four svelte-shell additions, sandbox, release build at 37780e2, one 1280x720 output, idle, run one after the other: svelte-shell ea60424 83.5 MiB PSS, d43960a 106.6 MiB (six steady samples each, no swap, 0 CPU ticks in 5 s). So about 23 MiB more, for three new surfaces. Added to the 114 MiB of the gate run that suggests roughly 140 to 150 MiB on two monitors (estimate, not measured; notifications has a surface per output), under the 230 MB gate. The sandbox has no system bus and a small output, so its absolute numbers don't replace the gate run.

### History

- 2026-12-17T02:54:06.870Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.870Z -->

- 2026-12-17T02:54:06.925Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:06.925Z -->

- 2026-12-24T23:19:07.580Z — task triaged ready-for-human -> ready-for-human
<!-- docket:event id=triage-2026-12-24T23:19:07.580Z -->

<!-- docket:task-log:end -->
