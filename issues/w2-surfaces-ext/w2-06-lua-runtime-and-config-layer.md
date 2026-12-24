---
id: w2-06-lua-runtime-and-config-layer
title: W2-06 Lua runtime and config layer
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-34](../w3-parity/w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate (D-07 moved Lua to after wave 3); [W0-16](../w0-runtime/w0-16-manifest-file-loading.md) Manifest file loading; [W0-17](../w0-runtime/w0-17-config-layering-and-merge.md) Config layering and merge; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop

Port from:

- `../zig-shell/src/core/lua/vm.zig`
- `../zig-shell/src/core/lua/config_extract.zig`
- `../zig-shell/src/core/lua/lua.zig`
- `../zig-shell/docs/lua-config.md`

## Objective

Run `shell.lua` in a sandboxed VM and take config from it as the last layer.

Files:

- `crates/splinter/src/lua/mod.rs`
- `crates/splinter/src/lua/config.rs`
- `crates/splinter/src/lua/thread.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: errors need file and line, and config has to pass the normal validation
- Verify with: `cargo test -p splinter lua::`
- Escalate if: serde conversion loses which fields were present. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-06-lua-runtime-and-config-layer` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The VM is created, used and dropped on its own thread, which exists only when there is a `shell.lua`
- [ ] Waiting for the config has a time limit; a script that never returns does not stop the shell from starting (tested)
- [ ] `return {...}` and `config({...})` both work; the last `config()` wins
- [ ] `os`, `io`, `package` and `debug` are gone, with a test
- [ ] Errors carry file and line and keep the running config
- [ ] `toml(path)` loads through the W0-16 loader
- [ ] `cargo test -p splinter lua::` passes

## References

- `docs/sdk.md` → Lua
- `docs/config.md` → Layering


## Notes

From W0-17 (2026-12-18, roadmap #14): the user's `config.toml` may not set `lua`. Under Layering step 4 a shell whose manifest sets `lua` means the user's `shell.lua` never runs. Decide here how user Lua runs alongside the shell's, likely shell Lua first, then the user's.

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:02.349Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.349Z -->

- 2026-12-17T02:54:02.416Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.416Z -->

- 2026-12-24T22:31:33.199Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:31:33.199Z -->

<!-- docket:task-log:end -->
