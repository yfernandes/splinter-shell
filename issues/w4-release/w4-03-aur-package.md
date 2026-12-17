---
id: w4-03-aur-package
title: W4-03 AUR package
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, c2, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-34](../w3-parity/w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate

Waits on open decision: [D-05](../decisions/d-05-github-repository-names.md) GitHub repository names. Stays at `needs-info` until it closes.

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

## Acceptance Criteria

- [ ] Builds in a clean chroot
- [ ] Optional tools (recorders, power-profiles-daemon) are `optdepends`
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

<!-- docket:task-log:end -->
