---
id: w3-12-polkit-agent
title: W3-12 Polkit agent
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c3, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-11](../w3-parity/w3-11-polkit-request-reducer.md) Polkit request reducer

Port from:

- `../zig-shell/src/services/auth/polkit_agent.c`
- `../zig-shell/src/services/auth/polkit_service.zig`

## Objective

Register as the session's authentication agent and drive `polkit-agent-helper-1`.

Files:

- `crates/splinter-services/src/polkit/mod.rs`
- `crates/splinter-services/src/polkit/agent.rs`
- `crates/splinter-services/src/polkit/helper.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| polkit agent | `polkit.request`, `.prompt`, `.info`, `.error`, `.completed` | `polkit.respond`, `.cancel` | S | zbus_polkit + own AuthenticationAgent | 3 |

Owns: `polkit.request`, `polkit.prompt`, `polkit.info`, `polkit.error`, `polkit.completed`, `polkit.respond`, `polkit.cancel`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a D-Bus server, a setuid helper and passwords together
- Verify with: `cargo build && cargo test -p splinter-services polkit::`, then a live-session run by Yago
- Escalate if: the helper path or protocol differs on this polkit version (newer releases use a socket). If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Use `zbus_polkit` types for the authority calls.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-12-polkit-agent` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `pkexec` succeeds with the right password, and fails cleanly with a wrong one
- [x] Cancelling from either side ends the request
- [x] Another registered agent is logged and does not stop the process
- [x] Responses are wiped after use and never logged
- [x] `cargo build && cargo test -p splinter-services polkit::` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24 after a security review. Only you can do this one: it needs your password. About 10 minutes. Run `cargo build` in `splinter/` first.

**Rules**

- No package upgrades from start to finish.
- **Never quit the shell or the script, or press Ctrl+C on `pkexec`, while a password question is open.** Each counts as a wrong password, and three within 15 minutes lock the account for 10 minutes, `sudo` and login included.
- If a faillock count differs from the one given, stop and go to "Restore".

**Prepare**

1. Log in as root on another TTY (Ctrl+Alt+F3) and leave it open. If the account locks, run `faillock --user yago --reset` there.
2. `faillock --user yago` must show no entries. If it shows any, stop.
3. Baseline with noctalia: `pkexec true` with the right password. Never cancel this one. Still no faillock entries.
4. In noctalia: Settings, Security, turn "Polkit Agent" off.

**Start**

5. Terminal A (shows no window): `/home/yago/Projects/personal/incubating/caelestia-zig/splinter/target/debug/splinter-shell /home/yago/Projects/personal/incubating/caelestia-zig/briefings/polkit-manual/hidden`
6. Terminal B: `python3 /home/yago/Projects/personal/incubating/caelestia-zig/briefings/polkit-manual/polkit-dialog.py splinter-w312`
7. Wait until terminal A logs "registered as the polkit agent of session ...". No `pkexec` before that. If it logs "not the polkit agent", run `systemctl --user restart noctalia-shell` (the bar restarts) and wait for the line. If it doesn't come, go to "Restore".

**Test**

8. In terminal C, once per row: `pkexec --disable-internal-agent true; echo $?`. Answer in terminal B, then run `faillock --user yago` in terminal C and count the entries. Keep this order.

| # | In terminal B | Terminal B says | Exit code | faillock entries |
|---|---|---|---|---|
| 1 | right password | completed, ok: True | 0 | 0 |
| 2 | wrong password | completed, ok: False | not 0 | 1 |
| 3 | right password | completed, ok: True | 0 | 0 |
| 4 | only Enter (cancel) | cancelling, then ok: False | not 0 | 1 |
| 5 | right password | completed, ok: True | 0 | 0 |

**Restore**

9. No question may be open in terminal B. If one is, answer it with the right password.
10. Stop the test shell first: Ctrl+C in terminal A. Terminal B then says "the shell is gone".
11. Only then turn "Polkit Agent" on again in noctalia. In the other order noctalia is refused and stays without an agent.
12. `pkexec true` with the right password in noctalia's dialog. If it asks in the terminal instead, enter the password there, run `systemctl --user restart noctalia-shell` and try once more.
13. `faillock --user yago` must show no entries. Log out of the root TTY.

Then tick the two boxes and run `./task close w3-12-polkit-agent --commit eec8f57`.

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `eec8f57bd95b` feat(w3-12): polkit authentication agent
<!-- docket:commit hash=eec8f57bd95be0035bfe2f4b3db51eb54c8585ea -->

### Implementation Notes

#### 2026-12-24 22:16 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:16:34.329Z kind=comment -->

Merged after an opus security review (merge after fixes; fixes checked by the coordinator). Tested only against a mock authority on a private bus and a fake helper, never the real polkitd. From source, not tried: on this machine every end of an open prompt counts in pam_faillock, a cancel included; libpolkit-agent has the same problem (polkit issue 713). So an open prompt has no time limit, and one event that ends several requests costs at most one attempt. Separate unattended events can still add up. The agent registers only while polkit.request and polkit.prompt both have a subscriber. Upgrade trap, from source: systemd 262.3 or later with polkit 128-1.1 makes even the right password fail, with any agent; upgrade to polkit 128-2 at the same time. Also changed: runtime.rs (Service::watched_when_all), ctx.rs, auth/child.rs visibility. Evidence: full workspace tests green on the merged tree, polkit tests 10/10. Commits eec8f57, 9f99c02.

#### 2026-12-30 02:19 UTC — comment — human

<!-- docket:note id=note-2026-12-30T02:19:34.926Z kind=comment -->

comment Yago ran the five rounds on the live session on 2026-12-29 (debug build of 2fd3a7e, polkit 128, hidden test shell, terminal dialog; Noctalia's agent off). Right, wrong, right, cancel, right ended as authenticated, authentication failed, authenticated, cancelled by the user, authenticated. The system log agrees: pkexec ran the command three times, and refused with Not authorized and Request dismissed. faillock was empty at the start and the end; its count was not read between the rounds. The shell registers only once a dialog subscribes to polkit.*, so step 7 (wait for the log line) comes after step 6.

### History

- 2026-12-17T02:54:04.588Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.588Z -->

- 2026-12-17T02:54:04.641Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.641Z -->

- 2026-12-24T20:26:22.140Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:26:22.140Z -->

- 2026-12-24T22:16:34.403Z — claude released task
<!-- docket:event id=release-2026-12-24T22:16:34.403Z -->

- 2026-12-24T22:16:34.472Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T22:16:34.472Z -->

- 2026-12-30T02:19:35.046Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T02:19:35.046Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
