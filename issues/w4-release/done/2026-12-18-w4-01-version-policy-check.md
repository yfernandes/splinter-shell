---
id: w4-01-version-policy-check
title: W4-01 Version policy check
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c1, sdk, config]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-07](../w0-runtime/w0-07-sdk-package-scaffold.md) SDK package scaffold

## Objective

Keep the daemon and SDK versions equal.

Files:

- `crates/splinter/tests/version.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a one-file check
- Verify with: `cargo test -p splinter --test version`
- Escalate if: a release tool should own the version instead. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-01-version-policy-check` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Fails when any `packages/*/package.json` and the Cargo workspace version differ
- [x] The policy is stated in `packages/sdk/README.md`
- [x] `cargo test -p splinter --test version` passes

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `ec3afe26c320` test(w4-01): check that the daemon and npm packages share one version
<!-- docket:commit hash=ec3afe26c32026302d7da49458d0b80ff8ecd0cf -->

### Implementation Notes

#### 2026-12-17 21:34 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:34:06.463Z kind=needs-review -->

Commit ec3afe2 on easy-tasks. Model: gemini-4-hydrogen-medium, 38 s, 0 retries. My fixes: none.
Checked: whole diff, 5 tests, clippy, fmt. Changing one package version makes the test fail.
Doubts: none. Outside "Files": a Versions section in packages/sdk/README.md, which the criteria ask for.

### History

- 2026-12-17T02:54:07.084Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.084Z -->

- 2026-12-17T02:54:07.135Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.135Z -->

- 2026-12-17T21:29:05.984Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:29:05.984Z -->

- 2026-12-17T21:34:06.576Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:34:06.576Z -->

- 2026-12-17T21:34:06.628Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:34:06.628Z -->

- 2026-12-18T18:26:45.452Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:45.452Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
