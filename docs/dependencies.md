# Rust dependencies for Splinter services

Agreed 2026-12-16. Source survey: <https://claude.ai/artifact/QtLvM9VPXAhNALeAkVyEiE>
(crates.io data as of 2026-12-16). Splinter is a framework, so services are judged by what
shell authors need, not by what one shell uses.

## Runtime

- **Main thread: calloop** (as in blitz-spike): SCTK, Blitz, rquickjs, mlua. No async here.
- **Services thread: one tokio current-thread runtime.** zbus 6 with `default-features = false, features = ["tokio"]`.
  Events go to the UI via `calloop::channel`; commands come back on `tokio::sync::mpsc`.
- **PipeWire: its own thread** with `pipewire::MainLoop`, same channel back to calloop.
- Why tokio: system-tray, nmrs, bluer and greetd_ipc all require it. One runtime, no adapters.
- Why zbus 6: shipped 2026-10-16; official z-galaxy crates (zbus_polkit 7, zbus_systemd) are on it.
  system-tray is still on zbus 5, so a second zbus copy is carried until it bumps.
- Generate D-Bus proxies with `zbus-xmlgen` from live introspection, not by hand.
- Scripting: TS (rquickjs) is the main language; Lua (mlua) is the config/ricing surface.
  Both bind to the same Rust service broker so neither is second-class.

## Per module

| Module                        | Zig today                     | Pick                                                                  | Notes                                                                                                       |
| ----------------------------- | ----------------------------- | --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Layer-shell surfaces, outputs | shell/*.c, output/manager.zig | smithay-client-toolkit 0.21                                           | Already in spike                                                                                            |
| Session lock                  | session_lock                  | SCTK session_lock                                                     | Render lock surface with Blitz                                                                              |
| Toplevels                     | toplevels.c                   | wayland-protocols-wlr 0.3                                             | ~150 lines of Dispatch                                                                                      |
| Idle notify                   | idle.c                        | wayland-protocols 0.32 (staging)                                      |                                                                                                             |
| Idle inhibitor                | idle_inhibitor.c              | wayland-protocols 0.32 (unstable)                                     | Use the bar's surface                                                                                       |
| Screencopy                    | screencopy.c                  | libwayshot 0.10                                                       | Also gets ext-image-copy-capture; hand-roll fallback if API churns                                          |
| Hyprland IPC                  | hyprland/*                    | **Hand-roll**                                                         | UnixStream + serde_json; hyprland-rs stuck in beta. niri later: `niri-ipc`                                  |
| D-Bus base                    | dbus.c, variant.zig           | zbus 6.6                                                              | Drops GLib/GIO                                                                                              |
| Network                       | network/*                     | **Hand-roll** (read-only state)                                       | Wi-Fi connect/VPN later: nmrs if on zbus 6 by then, else proxies + SecretAgent. Keep API shaped for connect |
| Bluetooth                     | bluetooth/*                   | **Hand-roll**                                                         | zbus proxies: ObjectManager, Adapter1, Device1, Battery1. bluer only if pairing agent needed                |
| Power, battery                | power/*                       | **Hand-roll**                                                         | UPower, UPower.Device, PowerProfiles proxies                                                                |
| Notifications daemon          | notifications/*               | **Hand-roll**                                                         | zbus `#[interface]`; no server crate exists                                                                 |
| MPRIS                         | mpris/*                       | **Hand-roll**                                                         | Player proxy + NameOwnerChanged                                                                             |
| System tray                   | tray/*                        | system-tray 0.8                                                       | ironbar's tray; SNI watcher + host + dbusmenu                                                               |
| Polkit agent                  | auth/polkit_agent.c           | zbus_polkit 7.1                                                       | + own AuthenticationAgent interface spawning polkit-agent-helper-1                                          |
| Brightness                    | brightness/*                  | zbus_systemd 0.26201 (login1)                                         | Read sysfs, write via Session.SetBrightness (no udev rule)                                                  |
| Volume, sinks, sources        | audio/pipewire.c              | pipewire 0.10                                                         | libpulse-binding as fallback                                                                                |
| Audio capture                 | audio/capture.c               | pipewire 0.10                                                         | Stream API                                                                                                  |
| PAM (lock screen)             | auth/pam_child.c              | pam-sys 1.0.0-alpha5                                                  | Helper process: the binary re-executes itself. pam-client lacks pam_start_confdir                           |
| greetd                        | greetd/*                      | greetd_ipc 0.10 (tokio-codec)                                         |                                                                                                             |
| App launcher                  | apps/*                        | freedesktop-desktop-entry 0.8 + freedesktop-icons 0.4 + rusqlite 0.44 | rusqlite bundled                                                                                            |
| Image cache                   | image/*                       | image 0.25 + fast_image_resize 6.2                                    | Lossless WebP or PNG; drops gdk-pixbuf                                                                      |
| FS watch, dev reload          | filesystem/*, dev/watcher.zig | inotify 0.11                                                          | Debounce by hand                                                                                            |
| System stats                  | sysstat/*                     | procfs 0.18                                                           |                                                                                                             |
| IPC socket + broker           | core/ipc/*                    | **Hand-roll**                                                         | tokio UnixListener, serde_json, broadcast/watch                                                             |
| Config                        | core/lua/*                    | mlua 0.12 (lua54, vendored)                                           | Lua stays for ricing                                                                                        |
| Plugin manifest               | core/config/manifest.zig      | toml 1.2                                                              | Move off YAML (serde_yaml deprecated); serde-saphyr if YAML must stay                                       |
| Logging                       | core/log/*                    | tracing + tracing-subscriber                                          |                                                                                                             |

## Cargo.toml additions

Pin exact versions as blitz-spike does.

```toml
tokio = { version = "1.54", default-features = false, features = ["rt", "net", "sync", "time", "process", "macros"] }
zbus = { version = "6.6", default-features = false, features = ["tokio"] }
zbus_polkit = "7.1"
zbus_systemd = { version = "0.26201", features = ["login1"] }
system-tray = "0.8.9"            # pulls zbus 5 until upstream bumps
wayland-protocols = { version = "0.32", features = ["client", "staging", "unstable"] }
wayland-protocols-wlr = { version = "0.3", features = ["client"] }
libwayshot = "0.10"
pipewire = "0.10"
pam-sys = "1.0.0-alpha5"         # not pam-client: no pam_start_confdir, unwiped response copies
greetd_ipc = { version = "0.10", features = ["tokio-codec"] }
freedesktop-desktop-entry = "0.8"
freedesktop-icons = "0.4"
rusqlite = { version = "0.44", features = ["bundled"] }
image = "0.25"
fast_image_resize = "6.2"
inotify = "0.11"
procfs = "0.18"
serde_json = "1"
mlua = { version = "0.12", features = ["lua54", "vendored", "async", "serialize"] }
toml = "1.2"
tracing = "0.1"
tracing-subscriber = "0.3"
```

## Revisit when

- Wi-Fi connect / VPN lands: re-check nmrs (needs zbus 6).
- system-tray moves to zbus 6: drop the duplicate zbus.
- Pairing agent needed: re-check bluer.

## UI and runtime stack (from blitz-spike, added 2026-12-17)

Carried over with the spike's exact pins; bump together.

| Purpose                   | Crate                                                                      | Pin                                  |
| ------------------------- | -------------------------------------------------------------------------- | ------------------------------------ |
| DOM, style, layout, text  | blitz-dom, blitz-traits                                                    | =0.3.0-beta.7                        |
| Paint                     | blitz-paint                                                                | =0.3.0-beta.7                        |
| Renderers                 | anyrender =0.16.0, anyrender_vello =0.17.0, anyrender_vello_cpu =0.20.0    |                                      |
| GPU (Vello GPU path only) | wgpu                                                                       | =30.0.2 (must match anyrender_vello) |
| JS engine                 | rquickjs (QuickJS-ng)                                                      | =0.15.0                              |
| Wayland                   | smithay-client-toolkit (`system`)                                          | =0.21.1                              |
| Main loop                 | calloop                                                                    | the version SCTK 0.21.1 resolves     |
| Fonts, geometry, keys     | fontique =0.14.0, kurbo =0.13.1, keyboard-types =0.8.3, cursor-icon =1.2.0 |                                      |

Not picked yet (see roadmap.md, open decisions): `serde` + `serde_json` (certain).
TS type generation is `ts-rs` (D-03); pin the version when W0-06 adds it.
