---
id: w0-06-generated-typescript-channel-types
title: W0-06 Generated TypeScript channel types
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, c2, ipc, sdk]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-03](../w0-runtime/w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels

Waits on open decision: [D-03](../decisions/d-03-typescript-type-generation.md) TypeScript type generation. Stays at `needs-info` until it closes.

Port from:

- `../zig-shell/sdk/lib/ipc-types.ts`
- `../zig-shell/src/tools/ipc_codegen.zig`

## Objective

Generate `ipc-types.ts` from the Rust schema, with the same exported names the SDK client imports today.

Files:

- `sdk/src/ipc-types.ts` (generated)
- `crates/xtask/` or a build step, as D-03 decides
- `crates/splinter-ipc/src/schema/` (derives)

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the output has to match the type helpers the client relies on
- Verify with: `cargo test -p splinter-ipc types::`
- Escalate if: the generator cannot express optional-or-null fields or string unions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.

## Acceptance Criteria

- [ ] `IPC_VERSION`, `EventChannel`, `CommandChannel`, `PayloadOf`, `ArgsOf`, `ReplyOf` and the envelope types are exported
- [ ] A test fails when the committed file is stale
- [ ] The file starts with a "generated, do not edit" header
- [ ] `cargo test -p splinter-ipc types::` passes

## References

- `docs/sdk.md` → Bus client


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:53.820Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.820Z -->

- 2026-12-17T02:53:53.889Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.889Z -->

<!-- docket:task-log:end -->
