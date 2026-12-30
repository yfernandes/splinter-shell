---
id: w3-10-session-lock
title: W3-10 Session lock
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c3, live-session, ui, services]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [G1-03](../g1-text-input/done/2026-12-17-g1-03-fcitx5-run-and-text-input-decision.md) Fcitx5 run and text input decision; [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth; [W3-09](../w3-parity/w3-09-pam-authentication-service.md) PAM authentication service

**Decided (Yago, 2026-12-24):** a shell declares its lock surface as `[surfaces.lock]` with `kind = "lock"`: one per output, created only while locked. Layer-only keys (`layer`, `anchor`, `exclusive_zone`, ...) are a config error there.

Port from:

- `../zig-shell/src/services/session_lock/session_lock.c`
- `../zig-shell/src/services/session_lock/service.zig`

## Objective

Lock the session with ext-session-lock and render one Blitz surface per output.

Files:

- `crates/splinter-ui/src/lock.rs`
- `crates/splinter-ui/src/surface.rs`

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| session lock | `session.state` | `session.lock`, `.unlock` | M | SCTK session_lock | 3 |

Owns: `session.state`, `session.lock`, `session.unlock`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a security boundary: a crash or missed output must not expose the session
- Verify with: `cargo build && cargo test -p splinter-ui lock::`, then a live-session run by Yago
- Escalate if: unlocking can happen on any path without a successful `auth.result`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-10-session-lock` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `session.unlock` is refused unless `auth.result { ok: true }` arrived for this lock's conversation
- [x] A monitor plugged in while locked gets a lock surface
- [x] If the process dies, the compositor keeps the session locked
- [x] The unlock rule is a pure, tested function
- [x] `cargo build && cargo test -p splinter-ui lock::` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24 after a security review. Do the W3-09 check first: it proves the password part without a lock. This one can only be done by you.

**What you need:** about 20 minutes and no unsaved work. The code is merged; build master. Don't edit `shell.toml` during the test. Type your password only where a step says so.

**1. In the graphical session**

Noctalia locks after 600 s, turns the screen off after 660 s and suspends after 1200 s. Time on tty3 counts as idle, so turn all three off:
```sh
cp ~/.config/noctalia/config.toml ~/noctalia-config.before
# In ~/.config/noctalia/config.toml set enabled = false in these three tables:
#   [idle.behavior.lock]  [idle.behavior.screen-off]  [idle.behavior.lock-and-suspend]
noctalia msg config-reload
noctalia msg config-get idle.behavior.lock.enabled               # false
noctalia msg config-get idle.behavior.screen-off.enabled         # false
noctalia msg config-get idle.behavior.lock-and-suspend.enabled   # false
cd ~/Projects/personal/incubating/caelestia-zig/splinter && cargo build
```
Stop if one of them isn't `false`.

**2. Log in on both TTYs before anything is locked**
- Ctrl+Alt+F4: log in and get a root shell. Keep `faillock --user yago --reset` ready there.
- Ctrl+Alt+F3: log in as yourself. All commands below run here.
```sh
B=~/Projects/personal/incubating/caelestia-zig/splinter/target/debug/splinter-shell
D=~/Projects/personal/incubating/caelestia-zig/briefings/lock-manual
ctl()     { "$B" ctl --app-id splinter-lock-test "$@"; }
start()   { hyprctl -i 0 eval "hl.exec_cmd(\"$B $D > $HOME/lock-test.log 2>&1\")"; sleep 3; ctl get session.state; }
pid()     { pgrep -f "^$B $D"; }
restore() { hyprctl -i 0 eval "hl.config({ misc = { allow_session_lock_restore = $1 } })"; hyprctl -i 0 getoption misc:allow_session_lock_restore; }
loginctl list-sessions      # note the id of the graphical session, the one on tty1
faillock --user yago        # no failures listed
```

**3. Rehearse with nothing locked**
```sh
hyprctl -i 0 locked         # false
restore true                # bool: true
restore false               # bool: false
start                       # {"locked":false}
pid                         # exactly one number
```
If anything differs, stop here.

**4. First proof: getting out without a password**
```sh
ctl cmd session.lock        # ok: true, after about 5 s
hyprctl -i 0 locked         # true
```
Look at the graphical session (Ctrl+Alt+F1): the lock page is there. **Type nothing.** Back on tty3:
```sh
kill -9 $(pid)
hyprctl -i 0 locked         # still true: a dead shell doesn't unlock
hyprctl -i 0 eval 'hl.clear_crashed_lockscreen()'
hyprctl -i 0 locked         # false
```
Check that the desktop is back. If it isn't, go to "If you are stuck" and don't continue the test.

*If `session.lock` says "no reply":* run `hyprctl -i 0 locked` and `ctl get session.state`. If both say true, it is locked; go on. If only the first does, wait 5 s and look again. If it stays that way, `kill -9 $(pid)` and clear the lock as above.

**5. Second proof: a new shell takes over the lock**
```sh
start
ctl cmd session.lock        # ok: true
kill -9 $(pid)
hyprctl -i 0 locked         # true
restore true
start                       # {"locked":false} is right here: it doesn't hold the lock yet
ctl cmd session.lock        # ok: true
restore false               # at once; must say bool: false
ctl get session.state       # {"locked":true}
```
While restore is on, any of your programs could take the lock over, so keep that part short.

**6. One wrong password**

On the graphical session the page says "Locked. Type your password, then Enter." Type one wrong password and Enter. **Wait for "Wrong."**; keys are ignored until then. On tty3, `faillock --user yago` shows one failure.

**7. The right password**

Type it and press Enter. The desktop comes back. On tty3:
```sh
hyprctl -i 0 locked         # false
ctl get session.state       # {"locked":false}
faillock --user yago        # empty again
```
If it says "Wrong." or "Accepted, but still locked", **don't try a third time**. Run the faillock reset on tty4, then get out as in step 4.

**8. Optional: a second monitor**

`ctl cmd session.lock`, plug the monitor in, check that it shows the lock page, then unlock with the password.

**9. Clean up, unlocked**
```sh
hyprctl -i 0 locked         # must be false
kill $(pid)
restore false               # bool: false
faillock --user yago        # empty
rm ~/lock-test.log
```
In the graphical session, set the three `enabled` values back to `true`. Then:
```sh
diff ~/noctalia-config.before ~/.config/noctalia/config.toml && rm ~/noctalia-config.before
noctalia msg config-reload
noctalia msg config-get idle.behavior.lock.enabled               # true
noctalia msg config-get idle.behavior.screen-off.enabled         # true
noctalia msg config-get idle.behavior.lock-and-suspend.enabled   # true
```
Log out on tty3 and tty4.

**If you are stuck, in this order**
1. On the lock page press Escape, wait for "Type your password", and try again. Never more than two wrong tries in total; reset faillock on tty4 first.
2. On tty3: `ctl reload`. This helps only if the page shows an error.
3. `kill -9 $(pid)`, then the takeover from step 5, ending with `restore false`.
4. `kill -9 $(pid)`, then `hyprctl -i 0 eval 'hl.clear_crashed_lockscreen()'`. This unlocks without a password.
5. Last: `loginctl terminate-session ID` with the id from step 2. Everything open in that session is lost.

Then tick the last box and run `./task close w3-10-session-lock --commit 8d9e9c5`.

## References

- `docs/services.md` → Auth and session
- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `8d9e9c5602d6` feat(w3-10): session lock through ext-session-lock
<!-- docket:commit hash=8d9e9c5602d6a78c0b6c13e1a4e8905d4b3ea004 -->

### Implementation Notes

#### 2026-12-24 18:17 UTC — decision — claude

<!-- docket:note id=note-2026-12-24T18:17:50.647Z kind=decision -->

Yago, 2026-12-24: nested Hyprland is approved for lock tests, on these terms: only the inner WAYLAND_DISPLAY in the test shell's environment; a wrapper checks it before every session.lock and refuses wayland-1; private XDG_RUNTIME_DIR and D-Bus; own minimal config; opens unfocused on a headless output; PAM only through pam_permit/pam_deny in a private service directory. Check the isolation first without locking; if any check fails, stop and write the steps here. Never lock the real session.

#### 2026-12-24 19:44 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:44:29.468Z kind=comment -->

From the W3-09 security review, binding for this task. (1) Test setup: a real build always uses the PAM service 'login' and the private directory exists only in splinter-services' own unit tests. So the nested test shell must run in a mount namespace with a private /etc/pam.d (pam_permit/pam_deny only) bound over the real one, for example bwrap --dev-bind / / --ro-bind DIR /etc/pam.d ... The wrapper must check, from inside, that /etc/pam.d/login is the private file before it sends any auth.begin, as well as the WAYLAND_DISPLAY check before session.lock. No switch in the binary. (2) Unlock only on an Authenticated value from auth::service_reporting (private channel), never on the auth.result event; began() must be after the lock engaged; use it once and act at once: never keep it waiting for a later session.unlock. (3) crates/splinter/src/run.rs registers auth::service() today: switch it to service_reporting; the file is outside this issue's list but allowed.

#### 2026-12-24 22:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:00:00.234Z kind=comment -->

Merged after an opus security review (merge after fixes; the fixes were checked by the coordinator). Unlocks only on Authenticated from the private channel; session.unlock while locked is always refused; every way out of the process leaves the session locked (SIGTERM, SIGINT and SIGKILL live in a nested Hyprland; panic by reasoning). Never run on the real session. Known limits: with misc.allow_session_lock_restore on, any client can take a live lock over and session.state then stays wrong until restart (keep it off except during recovery); SDK commands time out after 5 s while ctl waits 10 s for session.lock; the bus stays usable for the same user while locked. Test tools: briefings/hyprland-sandbox and briefings/lock-manual. Evidence: full workspace tests green on the merged tree, lock tests 10/10. Commits 8d9e9c5, f842453.

#### 2026-12-30 02:37 UTC — comment — human

<!-- docket:note id=note-2026-12-30T02:37:52.964Z kind=comment -->

comment Yago ran steps 1 to 7 and 9 on the live session on 2026-12-29 (debug build of 2fd3a7e, Hyprland 0.57.2, one monitor) and reports every result as expected: kill -9 left the session locked, clear_crashed_lockscreen gave the desktop back, a new shell took the lock over, one wrong password was refused and the right one unlocked. The log of the last shell and the system log confirm the takeover, the refusal, the unlock and a clean stop; the logs of the first two shells were overwritten, so the kill and the forced unlock rest on Yago's report. Afterwards: not locked, allow_session_lock_restore false, faillock empty, Noctalia's idle actions on. The optional second monitor (step 8) was not tried.

### History

- 2026-12-17T02:54:04.383Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.383Z -->

- 2026-12-17T02:54:04.436Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:04.436Z -->

- 2026-12-24T18:17:50.484Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:17:50.484Z -->

- 2026-12-24T20:02:10.965Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:02:10.965Z -->

- 2026-12-24T22:00:00.306Z — claude released task
<!-- docket:event id=release-2026-12-24T22:00:00.306Z -->

- 2026-12-24T22:00:00.381Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T22:00:00.381Z -->

- 2026-12-30T02:37:53.076Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T02:37:53.076Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
