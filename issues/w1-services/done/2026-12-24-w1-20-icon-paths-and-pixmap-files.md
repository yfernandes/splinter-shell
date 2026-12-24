---
id: w1-20-icon-paths-and-pixmap-files
title: W1-20 Icon paths and pixmap files
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx

`docs/services.md` sends notification pixmaps to the image cache, which is wave 3. This helper covers the wave 1 need; W3-18 can absorb it.

Port from:

- `../zig-shell/src/services/notifications/types.zig`
- `../zig-shell/src/services/tray/service.zig` (`parseIconPixmap`)

## Objective

Shared helper: resolve an icon name to a file, and write a raw pixmap to a PNG in the cache.

Files:

- `crates/splinter-services/src/icons/mod.rs`
- `crates/splinter-services/src/icons/pixmap.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: theme lookup rules, shared by three services
- Verify with: `cargo test -p splinter-services icons::`
- Escalate if: lookups are too slow to run on the services thread. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-20-icon-paths-and-pixmap-files` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `freedesktop-icons` lookup with a cache; absolute paths pass through
- [x] ARGB32 big-endian pixmaps become PNG files named by content hash under `$XDG_CACHE_HOME/<app_id>/`
- [x] The byte-order test from `notifications/types.zig` is ported
- [x] Tests use a temporary theme and cache directory
- [x] `cargo test -p splinter-services icons::` passes

## References

- `docs/services.md` → Desktop integration


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `f67bccefaf58` feat(w1-20): icon name lookup and pixmap-to-PNG helper
<!-- docket:commit hash=f67bccefaf58c5e32e2128c80e82672699ec08bd -->

### Implementation Notes

#### 2026-12-24 01:24 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:24:23.351Z kind=comment -->

PNGs go to <cache dir>/pixmaps/<hash>.png, pruned to 512 files and 64 MiB. Everything blocks: call through spawn_blocking. Theme lookups return PNG or SVG only. The theme comes from GTK's settings.ini, because freedesktop-icons' own helper runs gsettings and returns a display name. A theme installed after the first lookup is seen after a restart; an icon added to a known theme is found within 30 s. The crate's system theme lookup is only smoke-tested, since its paths are process-wide statics. file:// URIs are not percent-decoded: W1-22 adds that.

### History

- 2026-12-17T02:54:00.484Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.484Z -->

- 2026-12-17T02:54:00.558Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.558Z -->

- 2026-12-24T00:57:51.303Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:57:51.303Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
