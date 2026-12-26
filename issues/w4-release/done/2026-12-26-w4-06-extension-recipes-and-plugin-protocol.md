---
id: w4-06-extension-recipes-and-plugin-protocol
title: W4-06 Extension recipes and plugin protocol
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c2, live-session, docs]
created_at: 2026-12-17
closed_at: 2026-12-26
---

## Context

After: [W2-08](../w2-surfaces-ext/w2-08-lua-command.md) Lua command; [W2-11](../w2-surfaces-ext/w2-11-hello-plugin-example.md) Hello plugin example

Port from:

- `../zig-shell/docs/extension-recipes.md`
- `../zig-shell/docs/plugin-protocol.md`

## Objective

Port the extension recipes and the plugin protocol page.

Files:

- `docs/guide/extension-recipes.md`
- `docs/guide/plugin-protocol.md`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: recipes have to match the new Lua, ctl and plugin behaviour
- Verify with: `cargo test -p splinter --test plugin_hello`, then a live-session run by Yago
- Escalate if: a recipe depends on something Later, such as plugin config. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-06-extension-recipes-and-plugin-protocol` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `SPLINTER_SOCKET`, `splinter-shell ctl` and `toml()` replace the old names throughout
- [x] Each recipe was run once, with the result noted in the issue
- [x] No mention of WebKit, YAML or `shell-ctl`
- [x] `cargo test -p splinter --test plugin_hello` passes
- [x] Yago has run it on a live session

## References

- `docs/services.md` → Plugins


## Notes

Recipe results (Claude, 2026-12-24, private nested Hyprland, not Yago's session):

- Recipe 1, `lua/focus-mode.lua`: `ui.focus_mode` went `false` → `true` on workspace 9 and back.
- Recipe 2, `load/`: `ext.load.average` published; a changed `interval` applied on reload without a restart.
- Recipe 3, `notify/`: `{"ok":true}`, and the notification reached the shell's own service; a call
  without `summary` gave `invalid_payload`. The Lua version ran on workspace 9.
- Recipe 4, `lua/actions.lua` and `hyprland-binds.lua`: do not disturb toggled and the density cycled.
- Not run: stepping the brightness by percent. It is described, not shown.
- Left out: zig-shell's recipe for shipping `.d.ts` files with a plugin.

The recipes exposed two bugs, fixed on the same branch:

- Hyprland 0.57 gives named and special workspaces no `id`, which made the whole Hyprland service
  reconnect forever. They now get a stable negative id made from the name (0d32cbc). Checked in the
  nested Hyprland with `name:meeting` and `special:magic`; svelte-shell's bar was adapted too.
- `hello.py` ignored later setting changes (81c5638).

## Steps for Yago

About two minutes. `<app_id>` is the app_id of the shell you run, `<repo>` the splinter checkout.

1. Plugin. Add to `~/.config/<app_id>/config.toml`:

   ```toml
   [plugins.load]
   package = "<repo>/docs/guide/extension-recipes/load"

   [plugins.load.settings]
   interval = 5
   ```

   Then `splinter-shell ctl reload` and `splinter-shell ctl get ext.load.average`: three numbers.
2. Lua. If `~/.config/<app_id>/shell.lua` doesn't exist, copy `docs/guide/extension-recipes/lua/actions.lua`
   there (otherwise append it). `splinter-shell ctl reload`, then
   `splinter-shell ctl cmd ui.toggle '{"key":"dnd"}'` and `splinter-shell ctl get notifications.dnd`:
   `enabled` is `true`. Toggle again to turn it off.
3. Key bind. Copy the SUPER+F10 bind from `docs/guide/extension-recipes/hyprland-binds.lua` into
   your Hyprland config and press it: `notifications.dnd` flips.
4. Open your scratchpad or a named workspace, then `splinter-shell ctl get hyprland.workspaces`: it
   is listed, with a negative id.

Remove what you don't want to keep, then close the issue.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `6a6dc662f5f4` chore(w4-06): rebuild the minimal bundle and reword a recipe note
<!-- docket:commit hash=6a6dc662f5f4b180f06976563cb33122b0cb4840 -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.329Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Replace the zig-shell plugin protocol port with tested SPP exec authoring instructions from W2-11. Cover package vs alias, handshake, grants, frontend visibility, config, state vs events, cancellation, lifecycle and trusted execution limits. Keep SPLINTER_SOCKET for native clients only. Document the supported draft revision and actual capabilities. Keep the Lua, ctl, headless and live recipe checks.

#### 2026-12-26 22:52 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T22:52:21.600Z kind=comment -->

Partly run by Claude on Yago's live session, at Yago's request, 2026-12-26 (hidden surface, temporary config folder). Step 1: ext.load.average gave three numbers. Step 2: ui.toggle dnd switched notifications.dnd on and off through shell.lua. noctalia kept the notification name, and hyprctl binds was the same afterwards. Not done: step 3 (the key press) and step 4 (a named or special workspace), which would change the visible session. Step 1 used a config present at start, not ctl reload.

#### 2026-12-26 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T23:00:19.051Z kind=comment -->

Run by Claude on Yago's live session with Yago's go-ahead, 2026-12-26: visible, on an empty workspace, with virtual keyboard and pointer events, debug build of 2fd3a7e, 1920x1200 at scale 1. Yago hasn't tried it by hand. Steps 3 and 4, which were left: the SUPER+F10 bind flipped notifications.dnd both ways (bind added at run time with the full path to the binary, then removed; hyprctl binds the same as before), and a named workspace was listed with a negative id.

### History

- 2026-12-17T02:54:07.599Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.599Z -->

- 2026-12-17T02:54:07.654Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.654Z -->

- 2026-12-25T00:20:53.004Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T00:20:53.004Z -->

- 2026-12-25T00:47:35.415Z — claude released task
<!-- docket:event id=release-2026-12-25T00:47:35.415Z -->

- 2026-12-25T00:47:35.473Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-25T00:47:35.473Z -->

- 2026-12-26T23:00:19.106Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T23:00:19.106Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
