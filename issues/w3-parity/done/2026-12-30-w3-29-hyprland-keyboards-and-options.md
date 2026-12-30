---
id: w3-29-hyprland-keyboards-and-options
title: W3-29 Hyprland keyboards and options
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [W1-04](../w1-services/w1-04-hyprland-service.md) Hyprland service; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter

Sources:

- New, no zig source
- `../zig-shell/docs/service-interface-map.md` → `HyprExtras`, `HyprDevices`

## Objective

Publish keyboard layout and lock state, and selected Hyprland options.

Files:

- `crates/splinter-services/src/hyprland/extras.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Owns: `hyprland.keyboards`, `hyprland.options`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: lock state has no Hyprland event
- Verify with: `cargo build && cargo test -p splinter-services hyprland::`, then a live-session run by Yago
- Escalate if: lock state would need polling: stop and ask. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-29-hyprland-keyboards-and-options` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Layout changes come from events
- [x] Caps and num lock are correct after a change
- [x] Parsing of `j/devices` is tested on recorded JSON
- [x] Options refresh after a Hyprland config reload
- [x] `cargo build && cargo test -p splinter-services hyprland::` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24. Claude already ran it hidden on this session: two binds added, all 118 binds identical after the stop. Only real key presses are left. About 3 minutes, after `cargo build`.

```sh
B=~/Projects/personal/incubating/caelestia-zig/splinter/target/debug/splinter-shell
D=$(mktemp -d); echo 'export function start() {} export function dispatch() {}' > $D/app.js
printf 'app_id = "splinter-keys"\nui = "app.js"\nrenderer = "cpu"\n[surfaces.bar]\nlayer = "top"\nanchor = ["left", "right", "top"]\nheight = 24\nvisible = false\n' > $D/shell.toml
hyprctl binds > $D/before
$B $D > $D/log 2>&1 &
sleep 2; $B ctl --app-id splinter-keys sub hyprland.keyboards
```

1. Press Caps Lock twice and Num Lock twice. Each press prints a new line, and `caps_lock` or `num_lock` of the keyboard with `main: true` follows it. The LEDs and typing behave as always.
2. Ctrl+C ends the `sub`. Then `kill %1; sleep 1; hyprctl binds | diff $D/before - && echo same` must print `same`.

Then tick the last box and run `./task close w3-29-hyprland-keyboards-and-options --commit c7092d5`.

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `c7092d5f8db6` feat(w3-29): hyprland keyboards and options channels
<!-- docket:commit hash=c7092d5f8db673e8c52b090b8b8dbdadf35e3971 -->

### Implementation Notes

#### 2026-12-24 18:59 UTC — review — claude

<!-- docket:note id=note-2026-12-24T18:59:16.994Z kind=review -->

From the W3-03 review (opus), 2026-12-24. Lock keys: Hyprland has no event for them. Caelestia (svelte-shell/reference/shell/services/Hypr.qml, reloadDynamicConfs) adds runtime binds on Caps_Lock and Num_Lock with locked, non_consuming, ignore_mods and release, then re-reads j/devices, and adds them again on configreloaded. hl.dsp.event should arrive as custom>> on the socket we already read; unverified, needs a key press. The bind changes the running Hyprland config: WAIT for Yago's answer before building it. Don't use input.keyboard.key (sees all typing) or the LED sysfs files. Options: j/descriptions returns all of them in one request; on 0.57.2 entries are flat {name, current}, so don't copy Caelestia's parser; vectors come as arrays and must become space-separated text.

#### 2026-12-24 20:36 UTC — decision — claude

<!-- docket:note id=note-2026-12-24T20:36:21.541Z kind=decision -->

Yago, 2026-12-24: Splinter may add the runtime keybinds for Caps_Lock and Num_Lock to the running Hyprland session, on condition that they are removed again later. So: remove them on every orderly stop, never leave duplicates after a crash or restart (find and replace our own leftovers at start), never touch a bind that isn't ours, and add them again after a config reload. Tests run in the private sandbox Hyprland, not in Yago's session.

#### 2026-12-24 22:08 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:08:09.805Z kind=comment -->

Runtime binds on Caps_Lock and Num_Lock per instance, removed only through their own handles, never by key; dropped again on stop, reaped at the next start after SIGKILL, re-added after a config reload. Claude ran it hidden on Yago's live session with Yago's go-ahead, 2026-12-24: two binds added, 118 binds identical afterwards. Not verified: physical key presses (Yago), the binds on a lock screen, unplugging a keyboard (Hyprland has no event for it, so it shows at the next read). Beyond the file list: hyprland/{mod,socket}.rs, fixtures/. Evidence: full workspace tests green, hyprland tests 10/10.

#### 2026-12-30 02:55 UTC — comment — human

<!-- docket:note id=note-2026-12-30T02:55:46.762Z kind=comment -->

comment Yago pressed Num Lock on the laptop's keyboard on the live session on 2026-12-29 (debug build of 2fd3a7e, hidden test shell). The recorded hyprland.keyboards show num_lock going on and off on the main keyboard (fcitx5's virtual one) and on keyd's, and the last state equals hyprctl's. All 118 binds identical after the stop. Caps Lock was not pressed: keyd turns it into Escape on this laptop, and Yago agreed to test Num Lock only.

### History

- 2026-12-17T02:54:06.367Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.367Z -->

- 2026-12-17T02:54:06.415Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.415Z -->

- 2026-12-24T20:36:21.663Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:36:21.663Z -->

- 2026-12-24T22:08:09.866Z — claude released task
<!-- docket:event id=release-2026-12-24T22:08:09.866Z -->

- 2026-12-24T22:08:09.932Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T22:08:09.932Z -->

- 2026-12-30T02:55:46.877Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T02:55:46.877Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
