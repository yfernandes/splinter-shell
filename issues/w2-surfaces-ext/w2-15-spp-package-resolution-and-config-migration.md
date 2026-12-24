---
id: w2-15-spp-package-resolution-and-config-migration
title: W2-15 SPP package resolution and config migration
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext]
created_at: 2026-12-21
closed_at: null
---

## Context

After: W0-14 through W0-17 and W0-26 for reload wiring. See docs/plugins.md and docs/config.md. Check dependencies before claiming.

## Objective

Replace the pre-supervisor plugin command and channel lists with named package references. Resolve the merged shell policy and package into a validated launch plan without spawning.

Files: crates/splinter/src/config/, reload.rs, plugin fixtures, docs/config.md and affected config examples.

## Model routing

- Complexity: c3
- Verify with: cargo test -p splinter config:: and cargo test -p splinter reload::
- Escalate a required change to native Envelope v1 or a conflict with the reviewed SPP draft.

## Constraints

- Keep the framework build independent of the sibling spike and spec workspaces.
- Claim with --worktree pointing at the implementation checkout. Include w2-15-spp-package-resolution-and-config-migration in the commit message.

## Acceptance Criteria

- [ ] Parse package, enabled and restart_on_exit under the alias. Preserve user overrides and skip disabled packages. Update or reject legacy entries with actionable diagnostics.
- [ ] Validate package id, spec, exec entry under the package root, requirements, optional grants, provided keys and privacy. Test duplicate ids, alias collisions, path escapes and unsupported runtimes.
- [ ] Resolve private plugin settings and per-shell, per-id data and cache paths. Never publish settings through config.settings.
- [ ] Test reload changes for add, remove, replacement and settings only. Invalid replacement keeps the running config. Update fixture and merge tests.
- [ ] Config and reload tests pass. Document the actual supported manifest subset.

## References

- docs/plugins.md
- docs/architecture.md

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-21T18:17:01.295Z — task created by human
<!-- docket:event id=create-2026-12-21T18:17:01.295Z -->

- 2026-12-21T18:17:01.346Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-21T18:17:01.346Z -->

- 2026-12-24T11:24:45.283Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:45.283Z -->

<!-- docket:task-log:end -->
