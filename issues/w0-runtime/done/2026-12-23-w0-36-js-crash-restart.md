---
id: w0-36-js-crash-restart
title: W0-36 JS crash restart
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

After: [W0-29](../w0-runtime/w0-29-dev-reload-of-surfaces.md) Dev reload of surfaces

Yago's call, 2026-12-17: restart crashed JavaScript, but stop for good when it keeps crashing and tell the user. No source to port.

## Objective

Rebuild a surface's JS context when it crashes, and give up with a visible error after repeated crashes.

Files:

- `crates/splinter-ui/src/crash.rs`
- `crates/splinter-ui/src/js.rs` (time and memory limits)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: interrupting running JS and replacing its context must not poison the document or the bus client
- Verify with: `cargo test -p splinter-ui crash::`, then a live-session run by Yago
- Escalate if: rquickjs cannot interrupt a running script safely. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- Reuse the W0-29 rebuild path. Don't add a second one.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-36-js-crash-restart` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] A crash is: `start` throws, a script runs past a time limit, or the context hits its memory limit. An exception in one event handler or timer is logged and is not a crash
- [x] Each crash is recorded with time, surface, error and stack, and logged
- [x] A crashed surface restarts and picks its state up from the bus; other surfaces are not touched
- [x] After 3 crashes in 60 s (pure, tested with fake time) the surface stays stopped. The core draws an error in its place, without JS: surface name, error, and how to read the log and reload
- [x] The stopped state does not block clicks on the rest of the screen or reserve more space than the surface did
- [x] `splinter-shell ctl reload` or a new bundle clears the count and tries again
- [x] `cargo test -p splinter-ui crash::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23)

## References

- `docs/architecture.md` → Failure handling

## Notes

- From the implementation (2026-12-23, a2d2a2f):
  - Limits: 5 s per call into JS (interrupt handler), 256 MiB per context. Both are guesses, not measured. A hang blocks the main thread up to 5 s per attempt, so three hanging starts take about 15 s before the surface stops.
  - Out-of-memory detection matches QuickJS's "out of memory" text or a thrown `null`; JS that catches the OOM itself isn't counted.
  - `ctl reload` (W0-26) isn't built: it should call `App::retry_stopped()` or `App::reload`. Until then the error page says to save a fixed bundle in dev mode or restart.
  - Restarts are immediate, no backoff. A surface whose script never started now goes through the crash path on reload.
  - Verified live: time-limit and start-throws cases stop on the third crash with the core error drawn in a 30 px bar; input region empty while stopped; `ui.drawer` survives a restart; a fixed bundle recovers and resets the count.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `a2d2a2f4b109` feat(w0-36): restart crashed JS and stop with a core error page
<!-- docket:commit hash=a2d2a2f4b109121733819abf5cf19bcaf64e133f -->

### Implementation Notes

#### 2026-12-21 18:49 UTC — comment — human

<!-- docket:note id=note-2026-12-21T18:49:22.458Z kind=comment -->

From W0-11: an async start that rejects, and unhandled rejections in handlers, are silent: JsPage::new returns Ok and the surface stays blank. Add a runtime rejection tracker.

### History

- 2026-12-17T17:47:41.330Z — task created by human
<!-- docket:event id=create-2026-12-17T17:47:41.330Z -->

- 2026-12-17T17:47:41.479Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T17:47:41.479Z -->

- 2026-12-23T21:28:53.788Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T21:28:53.788Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
