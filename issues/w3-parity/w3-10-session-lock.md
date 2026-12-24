---
id: w3-10-session-lock
title: W3-10 Session lock
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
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

### History

- 2026-12-17T02:54:04.383Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.383Z -->

- 2026-12-17T02:54:04.436Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:04.436Z -->

- 2026-12-24T18:17:50.484Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:17:50.484Z -->

<!-- docket:task-log:end -->
