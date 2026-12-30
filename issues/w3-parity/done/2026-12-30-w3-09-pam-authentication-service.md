---
id: w3-09-pam-authentication-service
title: W3-09 PAM authentication service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c3, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-08](../w3-parity/w3-08-pam-conversation-reducer-and-frames.md) PAM conversation reducer and frames

Port from:

- `../zig-shell/src/services/auth/service.zig`
- `../zig-shell/src/services/auth/pam_child.c`

## Objective

Run PAM conversations in a forked child and expose them on the bus.

Files:

- `crates/splinter-services/src/auth/mod.rs`
- `crates/splinter-services/src/auth/child.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| auth (PAM) | `auth.prompt`, `.result` | `auth.begin`, `.respond`, `.cancel` | S + forked child | pam-client | 3 |

Owns: `auth.prompt`, `auth.result`, `auth.begin`, `auth.respond`, `auth.cancel`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: forking from a multi-threaded process, with passwords in memory
- Verify with: `cargo build && cargo test -p splinter-services auth::`, then a live-session run by Yago
- Escalate if: the child cannot safely run PAM after `fork` without `exec`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-09-pam-authentication-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Wrong password, right password, cancel and a crashing child all end in one `auth.result`
- [x] Responses are wiped after use and never logged
- [x] The child holds no Wayland, D-Bus or socket descriptors
- [x] Several conversations can run, as in zig
- [x] `cargo build && cargo test -p splinter-services auth::` passes
- [x] Yago has run it on a live session

## Steps for Yago

Merged on 2026-12-24 after a security review. What is left is a check with your real password, which only you can do. About five minutes.

Don't use `ctl cmd auth.respond`: the password would land in `ps` and the shell history. Don't use `sudo` during the check: it uses the same failure counter. Save this as `/var/tmp/try-auth.py`:

```python
import getpass, json, os, socket
s = socket.socket(socket.AF_UNIX)
s.connect(os.environ["XDG_RUNTIME_DIR"] + "/splinter-minimal/ipc.sock")
f, n = s.makefile("r"), 0
def send(kind, channel, payload=None):
    global n; n += 1
    s.sendall((json.dumps({"v": 1, "type": kind, "id": str(n), "channel": channel, "payload": payload}) + "\n").encode())
send("subscribe", "auth.*"); send("command", "auth.begin", {})
for line in f:
    m = json.loads(line); p = m.get("payload") or {}; c = m.get("channel")
    print(m["type"], c, p)
    if m["type"] == "error" or (c in ("auth.begin", "auth.respond") and not p.get("ok")): break
    if c == "auth.prompt" and p["style"].startswith("echo"):
        cid = {"conversation_id": p["conversation_id"]}
        try: text = getpass.getpass("answer (empty or Ctrl-C cancels): ")
        except KeyboardInterrupt: text = ""
        if text: send("command", "auth.respond", {**cid, "prompt_id": p["prompt_id"], "response": text})
        else: send("command", "auth.cancel", cid)
    if c == "auth.result": break
```

1. **Safety net first.** On a second TTY (Ctrl+Alt+F3), log in, open a root shell and leave it open. If anything locks, run `faillock --user yago --reset` there.
2. Back in the session: `faillock --user "$USER"`. Go on only if no line has a `V` in the Valid column. Otherwise run `faillock --user "$USER" --reset` and check again.
3. In the repo: `cargo build`, then `target/debug/splinter-shell examples/minimal`. A 32 px bar appears. Leave it running and use another terminal.
4. **Cancel.** Run `python3 /var/tmp/try-auth.py` and press Enter without typing. Expect `auth.result` with `ok: False` and reason `cancelled`, at once. After that, `faillock --user "$USER"`: expect no `V` entry. If there is one, stop, reset and report it.
5. **Wrong password, once only.** Run the script again with a wrong password. Expect `ok: False` after about two seconds. After the result, `faillock --user "$USER"`: expect exactly one `V` entry. With none or more, stop, reset and report it.
6. **Right password.** Run the script again with the right one. Expect `ok: True`, and after it no `V` entry. If it fails, stop and run `faillock --user "$USER" --reset` before any other try, here or with `sudo`: three failures lock the account for 10 minutes, `sudo` and login included.
7. **Clean up.** Stop the shell with Ctrl-C. `pgrep -f internal-pam-helper` should print nothing. Delete `/var/tmp/try-auth.py`, check `faillock --user "$USER"` once more and close the root shell.

Then tick the last box and run `./task close w3-09-pam-authentication-service --commit 37587d9`.

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `37587d95783e` feat(w3-09): PAM authentication service
<!-- docket:commit hash=37587d95783ea5ca5af563d6f5b12cc59f62a34a -->

### Implementation Notes

#### 2026-12-24 20:01 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T20:01:58.143Z kind=comment -->

Merged after an opus security review (first: merge after fixes; second: merge). Fork vs exec: the daemon is multithreaded, so the helper is /proc/self/exe re-executed with a private argument, dispatched first in main. PAM service fixed to 'login', as in zig; any other service or user is refused; pam_start_confdir exists only in this crate's unit tests. An answer followed by a cancel still counts for faillock; a cancel before any answer records nothing; empty answers to hidden prompts are refused. W3-10 must use service_reporting (private channel). pam-client replaced by pam-sys 1.0.0-alpha5, already in the lockfile, because pam-client has no confdir support and doesn't wipe. Known limits: a SIGKILL of the daemon can lose the record of an answer still being checked; an expired password doesn't unlock (log in on a TTY); PAM messages are in English; copies in QuickJS, the DOM and kernel buffers aren't wiped. Evidence: full workspace tests green on 20f067f, new tests 10/10, live refusals only; the real service was never contacted. Commits 37587d9, bbae03c, 20f067f.

#### 2026-12-30 02:11 UTC — comment — human

<!-- docket:note id=note-2026-12-30T02:11:36.527Z kind=comment -->

comment Yago ran it on the live session on 2026-12-29 with his own password typed in his own terminal (debug build of 2fd3a7e, examples/minimal). Cancel: ok false, cancelled, 0 faillock entries. One wrong password: ok false, Authentication failure, exactly 1 entry. Right password: ok true, 0 entries. No helper process left after the runs; the log holds no response.

### History

- 2026-12-17T02:54:04.280Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.280Z -->

- 2026-12-17T02:54:04.329Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.329Z -->

- 2026-12-24T19:11:08.527Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T19:11:08.527Z -->

- 2026-12-24T20:01:58.208Z — claude released task
<!-- docket:event id=release-2026-12-24T20:01:58.208Z -->

- 2026-12-24T20:01:58.263Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T20:01:58.263Z -->

- 2026-12-30T02:11:45.208Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T02:11:45.208Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
