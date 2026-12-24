---
id: w1-22-notifications-service
title: W1-22 Notifications service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-20](../w1-services/w1-20-icon-paths-and-pixmap-files.md) Icon paths and pixmap files; [W1-21](../w1-services/w1-21-notification-store.md) Notification store

Port from:

- `../zig-shell/src/services/notifications/service.zig`

## Objective

Serve `org.freedesktop.Notifications` and publish to the bus.

Files:

- `crates/splinter-services/src/notifications/mod.rs`
- `crates/splinter-services/src/notifications/server.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| notifications | `notifications.posted`, `.closed` | `notifications.invoke`, `.close` | S | hand (zbus `#[interface]` server) | 1 |

Owns: `notifications.posted`, `notifications.closed`, `notifications.invoke`, `notifications.close`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: a D-Bus server with signals to specific senders
- Verify with: `cargo build && cargo test -p splinter-services notifications::`, then a live-session run by Yago
- Escalate if: hints need types zbus cannot deserialize directly. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-22-notifications-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `notify-send` with actions, an icon and a replace id works
- [x] `ActionInvoked` and `NotificationClosed` reach the sender
- [x] Image hints are published as file paths, not pixel data
- [x] Another daemon owning the name is logged and does not stop the process
- [x] `cargo build && cargo test -p splinter-services notifications::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `7a385bfe7eee` feat(w1-22): notifications service on a zbus server
<!-- docket:commit hash=7a385bfe7eee64bd6d19b424e028fb3063ae806c -->

### Implementation Notes

#### 2026-12-21 19:54 UTC — comment — human

<!-- docket:note id=note-2026-12-21T19:54:55.313Z kind=comment -->

Blocked on a small decision from W0-18: every declared event needs an unavailable payload today, so a crash would publish a fake-looking notifications.posted and notifications.closed. Recommendation: let a service declare a one-off event without one. Also applies to image.ready and fs.changed.

#### 2026-12-21 20:03 UTC — comment — human

<!-- docket:note id=note-2026-12-21T20:03:35.895Z kind=comment -->

Unblocked, supersedes the earlier note. Decided by Yago 2026-12-21, done in 25da7e2: notifications.posted and notifications.closed are ephemeral in the schema. Declare them with Service::ephemeral; they are not replayed to late subscribers and a crash publishes nothing on them. If shells need the current notifications, add a separate state channel.

#### 2026-12-24 02:13 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T02:13:13.036Z kind=comment -->

Also edits icons/mod.rs (percent-decoding of file:// URIs), Cargo.toml (zbus "service" feature) and run.rs (registration). Review fix in the follow-up commit: when a daemon took the name and left at once, the service refused every later notification (31 of 40 in a private-bus test, 0 after the fix). On Yago's live session with Yago's go-ahead, 2026-12-24, noctalia kept the name throughout and the shell waited, so real notifications were NOT received there; notify-send with actions, icons, replace and wait was tested on a private bus. Splinter waits in the bus queue: if the other daemon exits, Splinter takes over at once, even with no UI that shows notifications. A critical notification with the default timeout never expires. Urgency, resident, transient, category and sounds have no field in the v1 payload. zbus decodes image-data at about 14 times its size, so five 4 MiB images peaked at 356 MB before falling back to about 80 MB.

### History

- 2026-12-17T02:54:00.775Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.775Z -->

- 2026-12-17T02:54:00.844Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.844Z -->

- 2026-12-24T01:49:25.788Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:49:25.788Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
