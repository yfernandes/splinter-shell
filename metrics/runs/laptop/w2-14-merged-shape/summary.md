# W2-14: merged shape element (laptop, 2026-12-24)

Task `w2-14-merged-shape-element`. Release build, Vello CPU on one thread, 1920x1200 at scale 1,
one full-screen surface. The shell is in `shell/`: a frame, a bar and three panels that slide in and
out for 1 s with CSS transitions, about 60 elements with text.

- **merged**: panels and frame drawn by one `<merged-shape>`, with content.
- **bare**: the same without content.
- **plain**: the same content on ordinary CSS backgrounds, without frame or `<merged-shape>`.

**Other agents were compiling on this laptop throughout** (load average 3 to 17 on 16 threads), so
these are upper bounds. Compare rows, and repeat the live run on an idle machine before deciding
anything on them.

## Headless

No compositor or `wl_shm` copy; 600 animated frames, load average about 3. p50 / p95 / max in ms.

|        | outline            | style, layout, outline | paint              | frame                  |
| ------ | ------------------ | ---------------------- | ------------------ | ---------------------- |
| merged | 2.57 / 2.91 / 3.06 | 2.73 / 3.09 / 3.38     | 3.85 / 5.57 / 6.08 | **6.40 / 8.55 / 9.29** |
| bare   | 2.27 / 2.48 / 2.62 | 2.35 / 2.57 / 2.78     | 1.52 / 1.79 / 3.12 | 3.89 / 4.25 / 5.76     |
| plain  | none               | 0.11 / 0.16 / 0.29     | 3.41 / 5.19 / 5.76 | 3.52 / 5.35 / 5.98     |

```sh
cargo test --release -p splinter-ui merged_shape::tests::frame_times -- --ignored --nocapture
```

## Live

`SPLINTER_FRAME_STATS=1` on a Hyprland headless output, 1920x1200 at 60 Hz, input region `none`,
load average about 12. Range over the ten slides of a run, first run.

|               | work p50     | work p95    | late frames (over 25 ms) |
| ------------- | ------------ | ----------- | ------------------------ |
| merged        | 8.0 to 11.8  | 11.5 to 21.8 | 9 of 587                |
| bare          | 7.0 to 8.6   | 8.1 to 24.8 | 14 of 551                |
| plain         | 6.7 to 13.2  | 11.6 to 32.7 | 50 of 531               |
| merged on GPU | 5.5 to 21.1  | 7.7 to 38.8 | 25 of 466                |

In the slides that no compile job disturbed, merged ran at 60 fps with p95 11.5 to 14.3 ms. A second
run, with more compiling, was slower for merged and plain alike.

- **JS**: `requestAnimationFrame` was never called; JS took 0.00 to 0.01 ms per frame.
- **At rest**: 1 to 3 context switches in 4 s in most runs (87, 79 and 31 in three).
- **The 10 ms limit** is met headless. Live, on this busy machine, neither merged nor plain meets it.
  The element adds about 3 ms to a frame; the rest is repainting the whole surface.
