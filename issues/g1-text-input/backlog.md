# G1: Text input and IME

> Blitz's weakest area and the biggest open risk. It goes before anything else, because the launcher, lock screen and greeter depend on it.

## Goal

Know exactly what works and what each gap costs, then choose: patch Blitz, wait for upstream, or GPUI.

## Scope

- PORT-01 from `../blitz-spike/tasks/issues/port/`, with its acceptance criteria split over three issues: typing, IME wiring, and the live run with the decision.

## Decisions

- Work in blitz-spike, or in Splinter if the host code has moved by then (W0-11, W0-12).
- Any fix over about a day goes to Yago.

## Exit criteria

- [x] Typing, backspace, cursor and selection work in a launcher query field.
- [x] IME is tested with fcitx5, compose and CJK.
- [x] Every gap has a size, and Yago has chosen what to do with the large ones.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [G1-01](done/2026-12-17-g1-01-port-01-launcher-text-input.md) PORT-01 Launcher text input — `c3`, `live-session`, done
- [x] [G1-02](done/2026-12-17-g1-02-input-method-events-through-text-input-v3.md) Input method events through text-input-v3 — `c3`, `live-session`, done
- [x] [G1-03](done/2026-12-17-g1-03-fcitx5-run-and-text-input-decision.md) Fcitx5 run and text input decision — `human`, `live-session`, done
