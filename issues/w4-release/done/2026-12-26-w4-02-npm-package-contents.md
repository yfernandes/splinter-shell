---
id: w4-02-npm-package-contents
title: W4-02 NPM package contents
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c1, sdk]
created_at: 2026-12-17
closed_at: 2026-12-26
---

## Context

After: [W0-10](../w0-runtime/w0-10-sdk-svelte-renderer-and-vite-preset.md) SDK Svelte renderer and Vite preset; [W0-31](../w0-runtime/w0-31-minimal-example-shell.md) Minimal example shell; [W4-01](../w4-release/w4-01-version-policy-check.md) Version policy check

Decided 2026-12-17, see `docs/roadmap.md`: [D-04](../decisions/done/2026-12-17-d-04-sdk-package-name.md) SDK package name.

## Objective

Make every package in `packages/` publishable and check what each ships.

Files:

- `packages/sdk/package.json`
- `packages/sdk/LICENSE`
- `packages/sdk/README.md`
- the same three files in `packages/svelte/`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: packaging metadata with a dry run
- Verify with: `bun run build && npm pack --dry-run --workspaces`
- Escalate if: the Vite preset cannot resolve its renderer from an installed package. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Do not publish; that is W4-07.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-02-npm-package-contents` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Every export of both packages ships built JS and type declarations
- [x] Installing only `@splinter-shell/sdk` does not pull in Svelte
- [x] No tests or fixtures sources beyond `./fixtures`
- [x] `examples/minimal` builds against the packed tarballs
- [x] `bun run build && npm pack --dry-run --workspaces` passes

## References

- `docs/sdk.md` → TypeScript SDK


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `6e8320f1028a` chore(w4-02): license the host GPL-3.0-only and the author packages MIT
<!-- docket:commit hash=6e8320f1028ad7ab83beb9ac046f3c364a938c18 -->

### Implementation Notes

#### 2026-12-24 22:34 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:34:56.431Z kind=comment -->

Built on branch w4-02-npm-package-contents (06994b6), not merged yet: merged together with W4-04 once W3-32 is done, because svelte-shell then needs splinter's packages built (bun run build). Exports point at dist/; the repo itself reads src/ through the splinter-source condition. bun run test:pack proves it against packed tarballs. Open: Yago's licence decision (MIT recommended).

#### 2026-12-24 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T23:00:35.520Z kind=comment -->

Merged with W4-04. test:pack installs the packed tarballs in fresh projects: SDK alone brings no Svelte, plain Node imports every export, examples/minimal builds the same. svelte-shell now builds these packages before check and build. Open: the LICENSE files, which need Yago's decision (MIT proposed). Everything else is done. Full workspace tests green on the merged tree. Commits 06994b6, 6d5c748.

#### 2026-12-26 22:15 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T22:15:12.560Z kind=comment -->

Licence decided by Yago on 2026-12-26: host (Rust crates) GPL-3.0-only; npm packages, template, examples and guide MIT. LICENSE files and package metadata are in the working tree, not committed yet. bun run test and test:pack pass and both tarballs ship LICENSE. After the commit nothing else is open here.

### History

- 2026-12-17T02:54:07.189Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.189Z -->

- 2026-12-17T02:54:07.246Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:07.246Z -->

- 2026-12-17T18:19:32.331Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.331Z -->

- 2026-12-24T22:14:37.733Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:14:37.733Z -->

- 2026-12-24T23:00:35.623Z — claude released task
<!-- docket:event id=release-2026-12-24T23:00:35.623Z -->

- 2026-12-24T23:00:35.732Z — task triaged open -> needs-info
<!-- docket:event id=triage-2026-12-24T23:00:35.732Z -->

- 2026-12-26T22:38:48.135Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-26T22:38:48.135Z -->

- 2026-12-26T22:38:48.194Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T22:38:48.194Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
