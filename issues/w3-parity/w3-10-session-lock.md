---
id: w3-10-session-lock
title: W3-10 Session lock
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c3, live-session, ui, services]
created_at: 2026-12-17
closed_at: null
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

- [ ] `session.unlock` is refused unless `auth.result { ok: true }` arrived for this lock's conversation
- [ ] A monitor plugged in while locked gets a lock surface
- [ ] If the process dies, the compositor keeps the session locked
- [ ] The unlock rule is a pure, tested function
- [ ] `cargo build && cargo test -p splinter-ui lock::` passes
- [ ] Yago has run it on a live session

## References

- `docs/services.md` → Auth and session
- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 18:17 UTC — decision — claude

<!-- docket:note id=note-2026-12-24T18:17:50.647Z kind=decision -->

Yago, 2026-12-24: nested Hyprland is approved for lock tests, on these terms: only the inner WAYLAND_DISPLAY in the test shell's environment; a wrapper checks it before every session.lock and refuses wayland-1; private XDG_RUNTIME_DIR and D-Bus; own minimal config; opens unfocused on a headless output; PAM only through pam_permit/pam_deny in a private service directory. Check the isolation first without locking; if any check fails, stop and write the steps here. Never lock the real session.

#### 2026-12-24 19:44 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:44:29.468Z kind=comment -->

From the W3-09 security review, binding for this task. (1) Test setup: a real build always uses the PAM service 'login' and the private directory exists only in splinter-services' own unit tests. So the nested test shell must run in a mount namespace with a private /etc/pam.d (pam_permit/pam_deny only) bound over the real one, for example bwrap --dev-bind / / --ro-bind DIR /etc/pam.d ... The wrapper must check, from inside, that /etc/pam.d/login is the private file before it sends any auth.begin, as well as the WAYLAND_DISPLAY check before session.lock. No switch in the binary. (2) Unlock only on an Authenticated value from auth::service_reporting (private channel), never on the auth.result event; began() must be after the lock engaged; use it once and act at once: never keep it waiting for a later session.unlock. (3) crates/splinter/src/run.rs registers auth::service() today: switch it to service_reporting; the file is outside this issue's list but allowed.

### History

- 2026-12-17T02:54:04.383Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.383Z -->

- 2026-12-17T02:54:04.436Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:04.436Z -->

- 2026-12-24T18:17:50.484Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:17:50.484Z -->

- 2026-12-24T20:02:10.965Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:02:10.965Z -->

<!-- docket:task-log:end -->
