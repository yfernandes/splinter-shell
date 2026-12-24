# Wave 3 memory gate, laptop (W3-34)

Run by Claude on 2026-12-24 on the laptop (Ryzen 7 5825U, 14.5 GiB RAM), Hyprland 0.57, release build
at `bf72dea`. Shell: svelte-shell at `750c4ae` (bar, OSD, dashboard, popouts, lock screen, not locked)
on live services, `renderer = "cpu"`, plus the Python plugin `examples/plugins/hello`. Outputs: eDP-1
(1920x1200, scale 1) and a headless second one (1920x1080, scale 2).

| Criterion | Result | Pass |
| --- | --- | --- |
| <= 230 MB PSS, 2 monitors, Vello CPU | **114 MiB** median of the 83 samples before any swapping (minutes 0 to 8), peak 116.7, daemon and plugin together. GPU 0 | yes |
| Idle wakeups | 0.83/s, 0.03% of one core over 120 s | yes |
| Lock, `pkexec`, greetd, daily use | Not run: they need Yago | open |

**Don't use the script's own median (59.1 MiB).** Other builds ran at the same time. From minute 8 the
kernel swapped out 20 MiB of the shell and dropped clean pages, and PSS counts neither. PSS plus swap
never went over 116.7 MiB.

Wave 2 was 102.8 MiB and 0.82 wakeups/s, with the second output at scale 1. So the result is about
11 MiB higher; the scale and the wave 3 services both changed, and which one costs what was not measured.

Limits: one run, 8 undisturbed minutes instead of 20; the second monitor has no scanout; noctalia ran
too and kept the notifications name; the compositor's cost is not included.
