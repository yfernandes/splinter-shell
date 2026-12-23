---
id: w0-36-js-crash-restart
title: W0-36 JS crash restart
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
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

- [ ] A crash is: `start` throws, a script runs past a time limit, or the context hits its memory limit. An exception in one event handler or timer is logged and is not a crash
- [ ] Each crash is recorded with time, surface, error and stack, and logged
- [ ] A crashed surface restarts and picks its state up from the bus; other surfaces are not touched
- [ ] After 3 crashes in 60 s (pure, tested with fake time) the surface stays stopped. The core draws an error in its place, without JS: surface name, error, and how to read the log and reload
- [ ] The stopped state does not block clicks on the rest of the screen or reserve more space than the surface did
- [ ] `splinter-shell ctl reload` or a new bundle clears the count and tries again
- [ ] `cargo test -p splinter-ui crash::` passes
- [ ] Yago has run it on a live session

## References

- `docs/architecture.md` → Failure handling

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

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

<!-- docket:task-log:end -->
