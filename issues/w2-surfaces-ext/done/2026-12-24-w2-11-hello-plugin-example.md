---
id: w2-11-hello-plugin-example
title: W2-11 Hello plugin example
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c1, docs]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W2-10](../w2-surfaces-ext/w2-10-plugin-supervisor.md) Plugin supervisor

Port from:

- `../zig-shell/plugins/examples/hello/hello.py`

## Objective

Write a minimal shell-script plugin and a Python one over stdin and stdout, and use them as end-to-end tests.

Files:

- `examples/plugins/hello/hello.sh`
- `examples/plugins/hello/hello.py`
- `crates/splinter/tests/plugin_hello.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a small script with a renamed variable
- Verify with: `cargo test -p splinter --test plugin_hello`
- Escalate if: the test needs a compositor. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-11-hello-plugin-example` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] (hello.sh and the line count dropped by the spp-scope note) `hello.sh` publishes an event in about 10 lines; `hello.py` also answers a command, with only the standard library
- [x] The test starts each through the supervisor and receives `ext.hello.greeting`
- [x] `cargo test -p splinter --test plugin_hello` passes

## References

- `docs/services.md` → Plugins


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `a2c92cbc99d3` feat(w2-11): add the hello plugin example and its headless test
<!-- docket:commit hash=a2c92cbc99d3419482e61d0390d1af5db3b7d30e -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.167Z kind=spp-scope -->

SPP planning update (docs/plugins.md). After W2-10 and W2-16. Replace the stdout-only shell script and line-count requirement with one standard-library Python exec package including plugin.toml, hello.py and the headless plugin_hello integration test. Exercise actual handshake, ready, public greeting state on ext.hello.greeting, command reply, transient event without replay, denied private access and crash/restart invalidation. Run through the real supervisor and broker with no compositor, sibling repos, Lune or Bun runner. Keep cargo test -p splinter --test plugin_hello.

#### 2026-12-24 13:11 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T13:11:48.972Z kind=comment -->

One Python package, examples/plugins/hello, as the spp-scope note asks. The test covers every item in that note. Checked: hello test 10 times by the agent and 5 more in review, full cargo test, fmt.
Claude ran it on Yago's live session with a release build, 2026-12-24: greeting read, greet command answered, state updated, service running, private state not visible, clean stop.
Edit outside the list: a pointer in docs/plugins.md.

### History

- 2026-12-17T02:54:03.048Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.048Z -->

- 2026-12-17T02:54:03.115Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.115Z -->

- 2026-12-24T12:49:02.256Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T12:49:02.256Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
