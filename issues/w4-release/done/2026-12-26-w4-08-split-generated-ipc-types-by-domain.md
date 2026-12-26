---
id: w4-08-split-generated-ipc-types-by-domain
title: W4-08 Split generated IPC types by domain
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release]
created_at: 2026-12-25
closed_at: 2026-12-26
---

## Context

After: [W0-37](../w0-runtime/done/2026-12-23-w0-37-generic-payload-types-in-the-ts-generator.md) Generic payload types in the TS generator

`packages/sdk/src/ipc-types.ts` is one generated file of almost 3,000 lines, sorted by type name, so
related types are scattered and it is hard to read. The Rust side is already split by domain, with one
module per service in `crates/splinter-ipc/src/schema/`.

Checked on 2026-12-24: grouped by Rust module, the payload types fall into about 25 files. `shell` is
the largest at roughly 380 lines and `audio` is about 200. No payload type references a type from
another module today, but the generator must handle it when one does.

## Objective

`cargo xtask ipc-types` writes one TypeScript file per schema module, and SDK imports don't change.

Proposed layout:

```text
packages/sdk/src/ipc-types.ts      re-exports every file below, plus the channel maps and envelopes
packages/sdk/src/ipc-types/audio.ts
packages/sdk/src/ipc-types/bluetooth.ts
...
```

How:

- `NamedType` in `types.rs` already stores the Rust path (`splinter_ipc::schema::audio::...`). Use the
  module segment as the file name, so a new service gets its own file with no list to maintain.
- `typescript()` returns a map of relative path to contents instead of one `String`.
- Record each type's dependencies while visiting it, and emit `import type` lines for those in
  another file. The channel maps need the same imports from every domain file.
- `sync_ipc_types` in xtask writes every file and deletes generated files that are no longer produced.

Files:

- `crates/splinter-ipc/src/types.rs`
- `crates/xtask/src/main.rs`
- `packages/sdk/src/ipc-types.ts` and `packages/sdk/src/ipc-types/` (regenerated, never edited by hand)
- `docs/sdk.md` → Types

## Model routing

- Complexity: c2
- Verify with: `cargo test -p splinter-ipc types::` and the SDK typecheck, tests and build
- Escalate if: the public SDK exports would have to change
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- Layout only: no type, channel or doc comment changes.
- `./ipc-types.js` stays the import path, so `index.ts`, `ipc-client.ts`, `plugin.ts`, the fixtures and
  the tests are untouched.
- Type names stay unique across the whole schema, because everything is re-exported from one place.
- Types outside `schema/` (`PluginErrorCode` in `plugin/codec.rs`) need a defined home.
- Only delete files that carry the generated header.

## Acceptance Criteria

- [x] Audio types are in `ipc-types/audio.ts`, and each other schema module that exports types has its own file
- [x] The names exported by `@splinter-shell/sdk` are the same before and after
- [x] A test covers a type that references a type from another module, and the import is generated
- [x] The stale check fails for a changed, missing or leftover generated file
- [x] A second run of `cargo xtask ipc-types` changes nothing
- [x] Doc comments are still present in the generated files
- [x] `cargo test -p splinter-ipc types::` and the SDK typecheck, tests and build pass

## References

- `docs/sdk.md` → Types
- `docs/roadmap.md` → decision 3 (TS type generation)
- ts-rs 12.0.1: `TS::visit_dependencies`

## Notes

- Not needed for the first release. The split also gives a generated docs site one page per domain.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `2fd3a7ef74a2` refactor(w4-08): split the generated IPC types by domain
<!-- docket:commit hash=2fd3a7ef74a23282e760462abd68014aa6aeb95d -->

### Implementation Notes

#### 2026-12-26 22:48 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T22:48:02.011Z kind=comment -->

Done in 2fd3a7e. Beyond the file list, at Yago's request: the generated files are formatted with Prettier 3.10.3 (package.json, bun.lock, packages/sdk/.prettierrc.json), so xtask ipc-types and build-release need bun install once. The Rust stale test ignores layout; bun run test checks it. PluginErrorCode lives in ipc-types/plugins.ts. 193 exported names unchanged.

### History

- 2026-12-25T01:21:39.523Z — task created by human
<!-- docket:event id=create-2026-12-25T01:21:39.523Z -->

- 2026-12-26T22:03:20.660Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-26T22:03:20.660Z -->

- 2026-12-26T22:38:43.567Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T22:38:43.567Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
