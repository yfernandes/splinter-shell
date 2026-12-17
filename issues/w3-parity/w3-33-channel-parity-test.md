---
id: w3-33-channel-parity-test
title: W3-33 Channel parity test
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c1, ipc, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter; [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands; [W2-03](../w2-surfaces-ext/w2-03-edge-claim-command.md) Edge claim command

## Objective

Check the Rust schema against the frozen zig reference.

Files:

- `crates/splinter-ipc/tests/parity.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a set comparison with a short exceptions list
- Verify with: `cargo test -p splinter-ipc --test parity`
- Escalate if: a channel is missing and not in the exceptions list: report it, do not add an exception. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.

## Acceptance Criteria

- [ ] Parses channel names from `docs/reference/zig-shell-ipc.md` and compares them with the registry
- [ ] Exceptions are listed in the test with a reason: `hyprland.focus`, `network.connect`, `network.disconnect`
- [ ] Also checks `idleInhibitor.*`, `polkit.*` and `screen.*`, which the reference lacks
- [ ] `cargo test -p splinter-ipc --test parity` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:06.770Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.770Z -->

- 2026-12-17T02:54:06.822Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.822Z -->

<!-- docket:task-log:end -->
