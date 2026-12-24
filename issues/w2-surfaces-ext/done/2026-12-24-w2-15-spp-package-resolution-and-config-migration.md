---
id: w2-15-spp-package-resolution-and-config-migration
title: W2-15 SPP package resolution and config migration
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext]
created_at: 2026-12-21
closed_at: 2026-12-24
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

- [x] Parse package, enabled and restart_on_exit under the alias. Preserve user overrides and skip disabled packages. Update or reject legacy entries with actionable diagnostics.
- [x] Validate package id, spec, exec entry under the package root, requirements, optional grants, provided keys and privacy. Test duplicate ids, alias collisions, path escapes and unsupported runtimes.
- [x] Resolve private plugin settings and per-shell, per-id data and cache paths. Never publish settings through config.settings.
- [x] Test reload changes for add, remove, replacement and settings only. Invalid replacement keeps the running config. Update fixture and merge tests.
- [x] Config and reload tests pass. Document the actual supported manifest subset.

## References

- docs/plugins.md
- docs/architecture.md

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `3d803e7445fd` feat(w2-15): resolve SPP packages into a launch plan
<!-- docket:commit hash=3d803e7445fde7bf834b7e796dc14dde41159a13 -->

### Implementation Notes

#### 2026-12-24 11:46 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T11:46:10.996Z kind=comment -->

Merged to master (3d803e7). New module config/packages.rs. Edits beyond the file list: run.rs (load_config moved to config::load::load_shell so it can be tested), one test field in ctl.rs, a sentence in docs/plugins.md. The warning for user-only surfaces and plugins now says "adding it", which is what always happened.
For W2-10: use Loaded.plugins and reload::Diff.plugins. Stop removed and replaced before starting anything, since an id can move between aliases. Create the data and cache directories. ConfigReload::apply only logs the plugin diff for now. A changed restart_on_exit is a replacement. A script edit alone is not noticed on reload; bump the package version.
Coverage: loading and diffing an invalid replacement are tested; ConfigReload::apply itself is not, because it needs an App. No live check (nothing is spawned).
Choices Yago may want to change: plugin data lives in $XDG_DATA_HOME/<app_id>/plugins/<id>/; a setting the package does not declare is dropped with a warning; one broken package stops the shell from starting (recommendation: W2-10 skips that plugin at startup and keeps reload strict).

### History

- 2026-12-21T18:17:01.295Z — task created by human
<!-- docket:event id=create-2026-12-21T18:17:01.295Z -->

- 2026-12-21T18:17:01.346Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-21T18:17:01.346Z -->

- 2026-12-24T11:24:45.283Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:45.283Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
