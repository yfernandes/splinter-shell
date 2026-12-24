# Wave 1 exit and memory gate, laptop part (W1-27)

Run by Claude on 2026-12-24 on the laptop (Ryzen 7 5825U, 14.5 GiB RAM), Hyprland 0.57, release
build at `c4a0752` (hash in `memory-2mon/machine.json`). Shell: svelte-shell bar, OSD and
dashboard on live services, `renderer = "cpu"`, `app_id = "caelestia-w127"`. Outputs: eDP-1
(1920x1200) and a headless second one (1920x1080), both at scale 1.

| Criterion | Result | Pass |
| --- | --- | --- |
| Bar and dashboard on live data, desktop and laptop | Laptop: a bar on both outputs, each with its own active workspace; the dashboard on one | laptop only |
| <= 230 MB PSS, 2 monitors, Vello CPU | **93.6 MiB** median over the last 10 of 20 min (93.4 to 93.6); RSS 99.9 MiB; GPU 0 | yes |
| Idle wakeups near zero | **0.62/s**, 0.033% of one core over 120 s | yes |
| Restarts recover | PipeWire: yes, on the real session. Hyprland and `bluetoothd`: only against mocks | partly |

Compared with wave 0 (60.7 MiB, 2.17 wakeups/s): 33 MiB more, for ten live services, the
dashboard surface and newer code (not split up). Wakeups fell although the services are live; the
bar's clock now wakes once a minute, not once a second. In a separate 60 s check the wakeups were
29 on the services thread and 14 on the main thread.

With the dashboard: 92.5 MiB closed, 96.4 to 96.8 MiB open (dash, media, performance), 96.9 MiB
10 s after closing. Short single readings, not a steady run.

PipeWire restart (`systemctl --user restart pipewire pipewire-pulse wireplumber`): the connection
was back after 0.5 s, the volumes and defaults were the same, and a command to the new node id
worked. Until then `audio.sink.default` reads volume 0, so a shell may flash an empty volume icon.

Limits: one run; the second monitor has no scanout; noctalia ran too and kept the notifications
name and its own bar; the compositor's cost is not included.
