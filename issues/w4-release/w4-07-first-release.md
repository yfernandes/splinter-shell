---
id: w4-07-first-release
title: W4-07 First release
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, human, live-session, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W4-01](../w4-release/w4-01-version-policy-check.md) Version policy check; [W4-02](../w4-release/w4-02-npm-package-contents.md) NPM package contents; [W4-03](../w4-release/w4-03-aur-package.md) AUR package; [W4-04](../w4-release/w4-04-shell-template.md) Shell template; [W4-05](../w4-release/w4-05-first-bar-guide.md) First bar guide; [W4-06](../w4-release/w4-06-extension-recipes-and-plugin-protocol.md) Extension recipes and plugin protocol

## Objective

Tag and publish the daemon and the SDK.

Files:

- Git tag, npm package, AUR package

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: publishing is public and needs credentials
- Verify with: manual: install both on a clean machine and run the template
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-07-first-release` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `npm install` and the AUR package give a working template shell
- [ ] Release notes list the known Blitz gaps

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:07.705Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.705Z -->

- 2026-12-17T02:54:07.761Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:07.761Z -->

<!-- docket:task-log:end -->
