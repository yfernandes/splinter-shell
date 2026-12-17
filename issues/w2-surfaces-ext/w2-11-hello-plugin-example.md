---
id: w2-11-hello-plugin-example
title: W2-11 Hello plugin example
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w2-surfaces-ext, c1, docs]
created_at: 2026-12-17
closed_at: null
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

- [ ] `hello.sh` publishes an event in about 10 lines; `hello.py` also answers a command, with only the standard library
- [ ] The test starts each through the supervisor and receives `ext.hello.greeting`
- [ ] `cargo test -p splinter --test plugin_hello` passes

## References

- `docs/services.md` → Plugins


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:03.048Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.048Z -->

- 2026-12-17T02:54:03.115Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.115Z -->

<!-- docket:task-log:end -->
