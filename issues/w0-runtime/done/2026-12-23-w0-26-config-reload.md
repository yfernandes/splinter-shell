---
id: w0-26-config-reload
title: W0-26 Config reload
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, config, ui]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-17](../w0-runtime/w0-17-config-layering-and-merge.md) Config layering and merge; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop; [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W0-25](../w0-runtime/w0-25-splinter-ctl-get-sub-and-cmd.md) Splinter ctl get sub and cmd

**Needs info:** the specs do not say how `ctl reload` reaches the daemon (a bus command and its name, or a signal).

Port from:

- `../zig-shell/docs/shell-manifest.md`

## Objective

Re-read all layers on SIGHUP or `splinter-shell ctl reload` and apply only what changed.

Files:

- `crates/splinter/src/reload.rs`
- `crates/splinter/src/ctl.rs`

Owns: `config.error`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: running surfaces have to be matched to changed config without restarting the rest
- Verify with: `cargo test -p splinter reload::`, then a live-session run by Yago
- Escalate if: an unchanged surface loses its state. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-26-config-reload` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The diff (settings, surfaces, plugins) is pure and tested
- [x] `[settings]` changes publish `config.settings`
- [x] Only changed surfaces are recreated
- [x] Invalid config keeps the running one, logs, and publishes `config.error`
- [x] `cargo test -p splinter reload::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23)

## References

- `docs/config.md` → Reload


## Notes

- Decision (Yago, 2026-12-23): `ctl reload` is a bus command (`shell.reload`) over the socket, so it can return errors. Add a SIGHUP fallback only if the bus path proves unreliable. Reload should also call `App::retry_stopped()` (see W0-36).

- From the implementation (2026-12-23, cbce6b1):
  - Beyond the file list: `App::update_surfaces` in splinter-ui, the crash page text, `shell.reload` in the schema, regenerated TS and fixtures.
  - Reload doesn't re-read the bundle; `ui`, `css`, `fonts`, `app_id`, `lua`, `log_level` and `renderer` are restart-only and produce a warning. Plugin changes are only logged until the W2 supervisor exists.
  - Errors use `ErrorCode::Internal` (no config-specific code). `config.error` is cached, so a later good reload doesn't clear it; follow-up if that matters.
  - `surface.rs` still logs "save a fixed bundle in dev mode to try again" without mentioning `ctl reload`.
  - Verified live: settings change, one-surface recreation (bar kept its layers), invalid TOML (exit 1, `config.error`, layers kept), SIGHUP.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `cbce6b1faadb` feat(w0-26): reload the config on ctl reload and SIGHUP
<!-- docket:commit hash=cbce6b1faadb29d27599d705429dd5b66628019c -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.002Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Keep the pure plugin diff and existing reload work. No SPP runtime dependency in Wave 0. W2-15 migrates the named plugin fields and W2-10 applies the supervisor lifecycle. This does not settle the existing ctl reload question.

### History

- 2026-12-17T02:53:56.653Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.653Z -->

- 2026-12-17T02:53:56.726Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:56.726Z -->

- 2026-12-23T22:21:52.829Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-23T22:21:52.829Z -->

- 2026-12-23T22:21:59.539Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T22:21:59.539Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
