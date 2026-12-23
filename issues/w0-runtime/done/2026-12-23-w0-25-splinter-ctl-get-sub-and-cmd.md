---
id: w0-25-splinter-ctl-get-sub-and-cmd
title: W0-25 Splinter ctl get sub and cmd
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, ipc]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-02](../w0-runtime/done/2026-12-17-w0-02-envelope-codec-and-channel-names.md) Envelope codec and channel names; [W0-15](../w0-runtime/w0-15-config-paths-and-shell-resolution.md) Config paths and shell resolution; [W0-24](../w0-runtime/w0-24-ipc-socket-server.md) IPC socket server

Port from:

- `../zig-shell/src/cli/main.zig`

## Objective

Port `shell-ctl` as `splinter-shell ctl`.

Files:

- `crates/splinter/src/ctl.rs`
- `crates/splinter/src/cli.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: socket discovery and output modes
- Verify with: `cargo test -p splinter ctl::`
- Escalate if: `get` cannot tell "no value yet" from "unknown channel". If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `ctl reload` is W0-26.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-25-splinter-ctl-get-sub-and-cmd` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `get`, `sub` and `cmd` behave as in `docs/sdk.md` → CLI, with non-zero exit on error
- [x] Socket: `--app-id`, then `$SPLINTER_SOCKET`, then the only socket under `$XDG_RUNTIME_DIR`
- [x] Pretty on a TTY, compact with `--json`; `sub` prints one line per event
- [x] Tests run against a fake server on a temporary socket
- [x] `cargo test -p splinter ctl::` passes

## References

- `docs/sdk.md` → CLI


## Notes

- From the implementation (2026-12-23, 043fc6b):
  - The broker has no `get` request and doesn't acknowledge a subscribe, so `get` treats 750 ms of silence as "no value yet". Under heavy load a slow reply could be misreported. A subscribe ack or a broker `get` would remove the heuristic; follow-up if it bites.
  - `sub` on a pattern prints `{"channel","payload"}` per line; an exact channel prints the bare payload. `cmd` with no argument sends `{}`.
  - Verified live against the running shell: get, --json, --app-id, sub, cmd ok/invalid/unknown, unknown channel, no running shell.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `043fc6bb0118` feat(w0-25): splinter-shell ctl get, sub and cmd
<!-- docket:commit hash=043fc6bb0118375c6479ef65ca9949d614195c79 -->

### Implementation Notes

### History

- 2026-12-17T02:53:56.509Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.509Z -->

- 2026-12-17T02:53:56.586Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.586Z -->

- 2026-12-23T20:19:22.192Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:19:22.192Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
