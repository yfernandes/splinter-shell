---
id: w0-06-generated-typescript-channel-types
title: W0-06 Generated TypeScript channel types
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, ipc, sdk]
created_at: 2026-12-17
closed_at: 2026-12-18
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

- [x] `IPC_VERSION`, `EventChannel`, `CommandChannel`, `PayloadOf`, `ArgsOf`, `ReplyOf` and the envelope types are exported
- [x] `cargo xtask ipc-types` writes the file with `ts-rs`; a test fails when the committed file is stale
- [x] `cargo xtask build-release` regenerates the file, says so if it changed, then runs `cargo build --release`; there is no `build.rs` for this
- [x] 64-bit integers come out as `number`, not `bigint`
- [x] The file starts with a "generated, do not edit" header
- [x] `cargo test -p splinter-ipc types::` passes

## References

- `docs/sdk.md` → Bus client


## Notes

Also part of this task on master: 653e785 7220987.

Known limit (Codex review 2026-12-18): a generic payload type cannot be registered twice. Follow-up undecided.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `01dad20daf9e` feat(w0-06): generate the TypeScript channel types
<!-- docket:commit hash=01dad20daf9e1ae57880a0356be01ac0a4ba17b4 -->

### Implementation Notes

#### 2026-12-17 21:50 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:50:06.050Z kind=needs-review -->

Commits 01dad20 (worker) and 7220987 (fixes) on easy-tasks. Model: gemini-4-carbon-medium, 832 s, no retry.
My changes: indentation of the generated envelopes, ts-rs feature no-serde-warnings, and the fixes below. Cargo.toml, lib.rs and .cargo/config.toml were prepared by me in an earlier commit.
Codex review of 01dad20, five findings. Fixed: envelope channel and payload are now correlated; `prefix.*` subscriptions are allowed by the types; an error envelope may name an unknown channel. Fixed differently: the error payload is still written by hand, with a test that pins the Rust shape. Not done: two instantiations of one generic payload type are refused as a duplicate name; the schema has no generic payloads and the error is loud. 7220987 itself has not been reviewed by Codex.
Checked: 41 tests, clippy, fmt; bigint mutation fails its test; strict tsc on the generated file with good and bad envelopes; build-release with a fake cargo (passes on exit code 7), no real release build run.
Doubt: ts-rs is a normal dependency of splinter-ipc, so the daemon links the generator.

### History

- 2026-12-17T02:53:53.820Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.820Z -->

- 2026-12-17T02:53:53.889Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.889Z -->

- 2026-12-17T18:19:32.098Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.098Z -->

- 2026-12-17T21:32:02.349Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:32:02.349Z -->

- 2026-12-17T21:50:06.140Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:50:06.140Z -->

- 2026-12-17T21:50:06.204Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:50:06.204Z -->

- 2026-12-18T18:26:43.144Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.144Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
