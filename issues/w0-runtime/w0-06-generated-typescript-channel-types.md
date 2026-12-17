---
id: w0-06-generated-typescript-channel-types
title: W0-06 Generated TypeScript channel types
status: in-progress
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c2, ipc, sdk]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels

Decided 2026-12-17, see `docs/roadmap.md`: [D-03](../decisions/done/2026-12-17-d-03-typescript-type-generation.md) TypeScript type generation.

Port from:

- `../zig-shell/sdk/lib/ipc-types.ts`
- `../zig-shell/src/tools/ipc_codegen.zig`

## Objective

Generate `ipc-types.ts` from the Rust schema, with the same exported names the SDK client imports today.

Files:

- `packages/sdk/src/ipc-types.ts` (generated)
- `crates/xtask/` (`ipc-types` and `build-release` commands) and the `cargo xtask` alias in `.cargo/config.toml`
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
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-06-generated-typescript-channel-types` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `IPC_VERSION`, `EventChannel`, `CommandChannel`, `PayloadOf`, `ArgsOf`, `ReplyOf` and the envelope types are exported
- [ ] `cargo xtask ipc-types` writes the file with `ts-rs`; a test fails when the committed file is stale
- [ ] `cargo xtask build-release` regenerates the file, says so if it changed, then runs `cargo build --release`; there is no `build.rs` for this
- [ ] 64-bit integers come out as `number`, not `bigint`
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

- 2026-12-17T18:19:32.098Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.098Z -->

- 2026-12-17T21:32:02.349Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:32:02.349Z -->

<!-- docket:task-log:end -->
