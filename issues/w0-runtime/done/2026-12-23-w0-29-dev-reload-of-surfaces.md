---
id: w0-29-dev-reload-of-surfaces
title: W0-29 Dev reload of surfaces
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-13](../w0-runtime/w0-13-bus-bridge-in-the-js-host.md) Bus bridge in the JS host; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop; [W0-27](../w0-runtime/w0-27-dev-bundle-watcher.md) Dev bundle watcher

## Objective

On a bundle change, rebuild each surface's document and JS context in place.

Files:

- `crates/splinter-ui/src/reload.rs`
- `crates/splinter/src/run.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a live surface swaps its document, context and bus client without dropping the Wayland surface
- Verify with: `cargo test -p splinter-ui reload::`, then a live-session run by Yago
- Escalate if: memory grows with every reload. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-29-dev-reload-of-surfaces` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The Wayland surface stays; document, JS context and subscriptions are replaced
- [x] A bundle that fails to load keeps the old one and logs the error
- [x] The new context gets the cached bus values, including `ui.*`, so an open drawer stays open
- [x] An offscreen test reloads twice and checks that old subscriptions are gone
- [x] `cargo test -p splinter-ui reload::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23)

## References

- `docs/architecture.md` → Failure handling


## Notes

- From the implementation (2026-12-23, ba9f8df):
  - The new page subscribes before the old client disconnects, so cached values (including `ui.*`) come from the normal replay and services never see zero watchers mid-reload.
  - Small edits outside the file list: surface.rs (`PageSource`, `ShellSurface::reload`), app.rs visibility, lib.rs, a test-only `JsPage::eval`.
  - Memory, release build, log_level warn, 100 reloads: RSS 31984 KB at 10, 32804 at 50, 33024 at 100, 25456 after 10 s idle. Growth flattens and is returned at idle, so no leak escalation.
  - Hover, focus and IME state are lost on reload (new nodes).

## Task Log

<!-- docket:task-log:start -->

### Commits

- `ba9f8dfafdda` feat(w0-29): rebuild surfaces in place on dev.changed
<!-- docket:commit hash=ba9f8dfafdda3c685b96259561a47665e69549ab -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.072Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.072Z -->

- 2026-12-17T02:53:57.141Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.141Z -->

- 2026-12-23T20:54:45.788Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:54:45.788Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
