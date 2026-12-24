# W2-14: merged shape element (laptop, 2026-12-24)

Task `w2-14-merged-shape-element`. Release build, Vello CPU on one thread, 1920x1200 at scale 1,
one full-screen surface. The shell is in `shell/`: a frame, a bar and three panels that slide in and
out for 1 s with CSS transitions, about 60 elements with text.

- **merged**: panels and frame drawn by one `<merged-shape>`, with content.
- **bare**: the same without content.
- **plain**: the same content on ordinary CSS backgrounds, without frame or `<merged-shape>`.

**Result: the 10 ms limit is met headless and missed live.** On an idle machine a live frame with the
element takes up to 11.1 ms p50 and 11.7 ms p95. It still runs at 60 fps, with 1 late frame in about
600. The same content on plain CSS stays under 10 ms p95.

## Headless

No compositor or `wl_shm` copy; 600 animated frames, load average about 2. p50 / p95 / max in ms.

|        | outline            | style, layout, outline | paint              | frame                  |
| ------ | ------------------ | ---------------------- | ------------------ | ---------------------- |
| merged | 2.60 / 2.93 / 3.07 | 2.77 / 3.13 / 3.65     | 3.82 / 5.63 / 6.28 | **6.36 / 8.64 / 9.22** |
| bare   | 2.29 / 2.52 / 2.66 | 2.38 / 2.60 / 2.73     | 1.51 / 1.85 / 2.81 | 3.91 / 4.32 / 5.25     |
| plain  | none               | 0.11 / 0.18 / 0.43     | 3.34 / 5.20 / 5.74 | 3.45 / 5.32 / 5.92     |

```sh
cargo test --release -p splinter-ui merged_shape::tests::frame_times -- --ignored --nocapture
```

## Live, idle machine

`SPLINTER_FRAME_STATS=1` on a Hyprland headless output, 1920x1200 at 60 Hz, input region `none`, load
average 2.0 falling to 0.6, on mains power with the `powersave` governor. Range over the 20 slides of
two runs, in ms.

|        | work p50     | work p95      | work max      | late frames (over 25 ms) |
| ------ | ------------ | ------------- | ------------- | ------------------------ |
| merged | 7.3 to 11.1  | 10.2 to 11.7  | 11.2 to 12.7  | 2 of 1197                |
| bare   | 6.5 to 7.2   | 7.3 to 8.1    | 7.5 to 9.7    | 2 of 1198                |
| plain  | 5.9 to 8.1   | 7.7 to 9.2    | 8.3 to 10.8   | 2 of 1197                |

The element adds about 2.5 ms to a frame at p95. The rest is repainting the whole surface.

## Live, busy machine

The first runs, with other agents compiling (load average about 12). Range over ten slides.

|               | work p50     | work p95     | late frames |
| ------------- | ------------ | ------------ | ----------- |
| merged        | 8.0 to 11.8  | 11.5 to 21.8 | 9 of 587    |
| bare          | 7.0 to 8.6   | 8.1 to 24.8  | 14 of 551   |
| plain         | 6.7 to 13.2  | 11.6 to 32.7 | 50 of 531   |
| merged on GPU | 5.5 to 21.1  | 7.7 to 38.8  | 25 of 466   |

The GPU renderer was not measured on the idle machine.

- **JS**: `requestAnimationFrame` was never called; JS took 0.00 to 0.02 ms per frame.
- **At rest**: 1 to 3 context switches in 4 s in most runs (87, 79 and 31 in three).
