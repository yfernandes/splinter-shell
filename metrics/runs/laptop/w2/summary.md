# Wave 2 exit and memory gate, laptop (W2-13)

Run by Claude on 2026-12-24 on the laptop (Ryzen 7 5825U, 14.5 GiB RAM), Hyprland 0.57, release build
at `c9b73e2`. Shell: svelte-shell at the W2-12 merge (bar, OSD, dashboard, popouts) on live services,
`renderer = "cpu"`, plus the Python plugin `examples/plugins/hello`. Outputs: eDP-1 (1920x1200) and a
headless second one (1920x1080), both at scale 1.

| Criterion | Result | Pass |
| --- | --- | --- |
| Bar popouts and tray menus | All open and close; input was synthetic and the tray item a test one (W2-12) | yes |
| Panels merge smoothly | 60 fps, 2 late frames in 1197 (W2-14), in its own test shell | yes |
| Python plugin on the live bus | State, command and restart after a kill (1.1 s) | yes |
| Suspend and resume report `session.sleep` | Not run: needs Yago | open |
| <= 230 MB PSS, 2 monitors, Vello CPU | **102.8 MiB** median over the last 10 of 20 min: daemon 96.3, plugin 6.6. GPU 0, no swap | yes |
| Idle wakeups near zero | Daemon **0.82/s**, 0.05% of one core over 120 s. Plugin: 0 in a separate 40 s | yes |

Wave 1 was 93.6 MiB and 0.62 wakeups/s without a plugin.

Popouts, short single readings of the daemon: 94.1 MiB before the first, 101.6 to 102.9 with one open,
102.5 three seconds after the last closed. Popouts were not open during the steady run.

Limits: one run; the second monitor has no scanout; noctalia ran too and kept the notifications name;
the compositor's cost is not included.
