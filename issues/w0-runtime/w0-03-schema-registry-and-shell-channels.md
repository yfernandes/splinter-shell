---
id: w0-03-schema-registry-and-shell-channels
title: W0-03 Schema registry and shell channels
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, c2, ipc]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-02](../w0-runtime/w0-02-envelope-codec-and-channel-names.md) Envelope codec and channel names

Waits on open decision: [D-02](../decisions/d-02-payload-field-casing.md) Payload field casing. Stays at `needs-info` until it closes.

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

## Acceptance Criteria

- [ ] One line registers an event (channel, payload) or a command (channel, args, reply)
- [ ] Unknown channels and invalid payloads are rejected with the error codes from `envelope.rs`
- [ ] Registered: `shell.monitors`, `shell.surface.setExclusiveZone`, `.setInputRegion`, `.claimEdge`, `.setKeyboardMode`, `.setVisible`, `config.settings`, `config.error`
- [ ] The casing rule is applied in one documented place
- [ ] Optional fields may be missing or null, as in the reference
- [ ] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Shell runtime


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:53.399Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.399Z -->

- 2026-12-17T02:53:53.473Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.473Z -->

<!-- docket:task-log:end -->
