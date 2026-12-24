---
id: w4-03-aur-package
title: W4-03 AUR package
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c2, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-34](../w3-parity/w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate

Decided 2026-12-17, see `docs/roadmap.md`: [D-05](../decisions/done/2026-12-17-d-05-github-repository-names.md) GitHub repository names.

Port from:

- `../zig-shell/packaging/aur/PKGBUILD`
- `../zig-shell/docs/packaging.md`

## Objective

Package the daemon for Arch.

Files:

- `packaging/aur/PKGBUILD`
- `packaging/aur/.SRCINFO`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: runtime dependencies have to be found from the binary
- Verify with: `cd packaging/aur && makepkg --printsrcinfo && namcap PKGBUILD`
- Escalate if: the build needs network access during `build()`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-03-aur-package` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The package is `splinter-shell` and installs `/usr/bin/splinter-shell` (D-05)
- [ ] Before starting: AUR account registration was closed on 2026-12-17. If it still is, ship the PKGBUILD in the repository only and note it here
- [ ] Builds in a clean chroot
- [ ] Optional tools (power-profiles-daemon) are `optdepends`
- [ ] Installs the binary, licence and `splinter/shells` directory
- [ ] `cd packaging/aur && makepkg --printsrcinfo && namcap PKGBUILD` passes

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:07.297Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.297Z -->

- 2026-12-17T02:54:07.350Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:07.350Z -->

- 2026-12-17T18:19:32.376Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.376Z -->

- 2026-12-24T23:00:46.747Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T23:00:46.747Z -->

<!-- docket:task-log:end -->
