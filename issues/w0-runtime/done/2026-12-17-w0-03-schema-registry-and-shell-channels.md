---
id: w0-03-schema-registry-and-shell-channels
title: W0-03 Schema registry and shell channels
status: done
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c2, ipc]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W0-02](../w0-runtime/done/2026-12-17-w0-02-envelope-codec-and-channel-names.md) Envelope codec and channel names

Decided 2026-12-17, see `docs/roadmap.md`: [D-02](../decisions/done/2026-12-17-d-02-payload-field-casing.md) Payload field casing.

Port from:

- `../zig-shell/src/core/ipc/schema.zig`
- `../zig-shell/src/core/ipc/schema_tests.zig`

## Objective

Build the registry that maps a channel to its Rust payload type and validates JSON against it, then register the shell channels.

Files:

- `crates/splinter-ipc/src/schema/mod.rs`
- `crates/splinter-ipc/src/schema/shell.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the registry shape is new and every service depends on it
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: registering one channel needs changes in more than its own schema file. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Types only. Services register their own channels in later schema tasks.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-03-schema-registry-and-shell-channels` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] One line registers an event (channel, payload) or a command (channel, args, reply)
- [x] Unknown channels and invalid payloads are rejected with the error codes from `envelope.rs`
- [x] Registered: `shell.monitors`, `shell.surface.set_exclusive_zone`, `.set_input_region`, `.claim_edge`, `.set_keyboard_mode`, `.set_visible`, `config.settings`, `config.error`
- [x] Payload fields and fixed string values are snake_case (D-02), checked by one test over the registered types; keys inside `config.settings` pass through unchanged
- [x] Optional fields may be missing or null, as in the reference
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Shell runtime


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0b1d7b6fae6` feat(w0-03): add the schema registry and shell channels
<!-- docket:commit hash=d0b1d7b6fae6520b696a9018f428693f60b62de9 -->

### Implementation Notes

### History

- 2026-12-17T02:53:53.399Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.399Z -->

- 2026-12-17T02:53:53.473Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.473Z -->

- 2026-12-17T18:19:32.053Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.053Z -->

- 2026-12-17T20:35:07.504Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T20:35:07.504Z -->

- 2026-12-17 — task closed by gemini
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
