---
id: d-10-popup-protocol
title: D-10 Popup protocol
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [decisions, human, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

Open decision 10 in `docs/roadmap.md`. Decide after W2-01, which tries both options.

After: [W2-01](../w2-surfaces-ext/w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts

Tasks waiting at `needs-info`:

- [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands

## Objective

Decide: Popups.

**Decided by Yago, 2026-12-24:** `xdg_popup` on the layer surface without a grab, plus a transparent layer surface per output that catches presses outside.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-10-popup-protocol` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/architecture.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `070bc1f10093` docs: decide the popup protocol and keep the CPU renderer for now
<!-- docket:commit hash=070bc1f10093986120d2c6ecf3a5c1bdf6822cd0 -->

### Implementation Notes

#### 2026-12-24 12:35 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:35:05.402Z kind=comment -->

Evidence from W2-01, for Yago to decide. Tested on Hyprland 0.57.2 only, with synthetic clicks. An agent's recommendation, not a decision.
A (recommended): xdg_popup on the bar's layer surface, no grab, plus a transparent layer surface per output that catches the outside press. The compositor places it, one click switches icons, hover and keybinds can open it, and the UI learns of the dismissal. Unknown: it gets no keyboard by itself (matters for Escape and a Wi-Fi password field); the likely fix, giving the parent the keyboard, is untested. The popup has to stack above the catcher, unchecked outside Hyprland. The outside press is swallowed.
B: xdg_popup with a grab. The compositor places it and gives it the keyboard. Switching icons probably takes two clicks (from Hyprland's source). A grab needs a recent press, so hover or a keybind may be refused by stricter compositors. A workspace switch took the keyboard away and left the popup open.
C: a separate layer surface plus the catcher. Explicit keyboard mode, Escape works. Splinter has to guess the bar's position, because layer-shell never reports it: after a live scale change the popup sat 35 px off and was cut, repeatably.
Same for all: clipping and stacking in the page, open time (90 to 100 ms, nearly all page start), about 8 MiB on first open, closing with the parent, several monitors, fractional scale.
Try them: SPLINTER_POPUP=xdg-catcher, xdg or layer.

#### 2026-12-24 12:56 UTC — comment — human

<!-- docket:note id=note-2026-12-24T12:56:21.567Z kind=comment -->

Yago chose option A in the session on 2026-12-24. The keyboard for the ungrabbed popup is left to W2-02.

### History

- 2026-12-17T02:54:08.646Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.646Z -->

- 2026-12-17T02:54:08.698Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.698Z -->

- 2026-12-24T12:56:21.688Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T12:56:21.688Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
