---
id: w0-37-generic-payload-types-in-the-ts-generator
title: W0-37 Generic payload types in the TS generator
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime]
created_at: 2026-12-18
closed_at: 2026-12-23
---

## Context

After: [W0-06](done/2026-12-18-w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Found by the Codex review of 01dad20 (2026-12-18). `register_type` in
`crates/splinter-ipc/src/types.rs` names each TS type after the Rust type without its generic
arguments. Two instantiations of one generic payload type, say `Page<Sink>` and `Page<Source>`,
both come out as `Page`, and the generator refuses the second as a duplicate TypeScript type name.

No payload in the schema is generic today, and the error is loud, so nothing is broken. It only
blocks the first service that wants a generic payload.

## Objective

Let one generic payload type appear in the schema with several type arguments.

Files:

- `crates/splinter-ipc/src/types.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated, never edited by hand)

## Model routing

- Complexity: c2
- Verify with: `cargo test -p splinter-ipc types::`
- Escalate if: ts-rs cannot emit a generic declaration without a patch
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- Prefer one generic TS declaration (`Page<T>`) used with each argument over one copy per
  instantiation.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put
  `w0-37-generic-payload-types-in-the-ts-generator` in the commit message.

## Acceptance Criteria

- [x] A test registers two channels whose payloads are two instantiations of one generic type, and generation succeeds
- [x] The generated TS typechecks, and each channel's `PayloadOf` resolves to the right instantiation
- [x] Two different Rust types with the same name are still refused as a duplicate
- [x] The committed `ipc-types.ts` is unchanged, or regenerated in the same commit
- [x] `cargo test -p splinter-ipc types::` passes

## References

- `docs/roadmap.md` → decision 3 (TS type generation)
- ts-rs 12.0.1: `TS::decl`, `TS::visit_generics`

## Notes

- From the implementation (2026-12-23, eaa92d2): one generic TS declaration (`Page<T>`) with arguments at each use (`Page<Sink>`). Clashes are now decided on the Rust base path (`type_name` cut at the first `<`), so two different types with one name are still refused. The TS typecheck of the test output was run by hand with tsc; it isn't part of the committed suite.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `eaa92d2cacbe` feat(w0-37): share one TS declaration across generic payload instantiations
<!-- docket:commit hash=eaa92d2cacbe6426f2fdde85931a43ce674cf28a -->

### Implementation Notes

### History

- 2026-12-18T18:37:20.998Z — task created by human
<!-- docket:event id=create-2026-12-18T18:37:20.998Z -->

- 2026-12-18T18:37:34.922Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-18T18:37:34.922Z -->

- 2026-12-23T21:28:53.847Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T21:28:53.847Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
