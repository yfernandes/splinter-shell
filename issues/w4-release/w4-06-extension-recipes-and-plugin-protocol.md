---
id: w4-06-extension-recipes-and-plugin-protocol
title: W4-06 Extension recipes and plugin protocol
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w4-release, c2, live-session, docs]
created_at: 2026-12-17
closed_at: null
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

- [ ] `SPLINTER_SOCKET`, `splinter-shell ctl` and `toml()` replace the old names throughout
- [ ] Each recipe was run once, with the result noted in the issue
- [ ] No mention of WebKit, YAML or `shell-ctl`
- [ ] `cargo test -p splinter --test plugin_hello` passes
- [ ] Yago has run it on a live session

## References

- `docs/services.md` → Plugins


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.329Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Replace the zig-shell plugin protocol port with tested SPP exec authoring instructions from W2-11. Cover package vs alias, handshake, grants, frontend visibility, config, state vs events, cancellation, lifecycle and trusted execution limits. Keep SPLINTER_SOCKET for native clients only. Document the supported draft revision and actual capabilities. Keep the Lua, ctl, headless and live recipe checks.

### History

- 2026-12-17T02:54:07.599Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.599Z -->

- 2026-12-17T02:54:07.654Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:07.654Z -->

- 2026-12-25T00:20:53.004Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T00:20:53.004Z -->

<!-- docket:task-log:end -->
