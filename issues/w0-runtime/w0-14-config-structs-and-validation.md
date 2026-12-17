---
id: w0-14-config-structs-and-validation
title: W0-14 Config structs and validation
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, c1, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-01](../w0-runtime/done/2026-12-17-w0-01-workspace-dependencies-and-crate-scaffolding.md) Workspace dependencies and crate scaffolding

Port from:

- `../zig-shell/src/core/config/config.zig`
- `../zig-shell/src/core/config/manifest.zig`
- `../zig-shell/src/core/config/tests.zig`

## Objective

Define the serde structs for the manifest and config, with defaults and validation, independent of the file format.

Files:

- `crates/splinter/src/config/mod.rs`
- `crates/splinter/src/config/types.rs`
- `crates/splinter/src/config/validate.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: the spec lists every field
- Verify with: `cargo test -p splinter config::`
- Escalate if: a field in `docs/config.md` has no clear type or default. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-14-config-structs-and-validation` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Every field in the `docs/config.md` example exists, with the same names and defaults
- [ ] `app_id` accepts only `[a-z0-9-]+`; the zig `validateAppId` tests are ported
- [ ] `surfaces` and `plugins` are maps keyed by name, with `enabled` (default true) on both and `order` (default 0) on surfaces
- [ ] Unknown anchors, layers and keyboard modes are rejected with a message naming the field
- [ ] Tests deserialize from `serde_json`, so they do not depend on D-01
- [ ] Presence of a field is kept, so layers can merge by presence
- [ ] `cargo test -p splinter config::` passes

## References

- `docs/config.md` → shell.toml


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:54.940Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.940Z -->

- 2026-12-17T02:53:55.014Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:55.014Z -->

<!-- docket:task-log:end -->
