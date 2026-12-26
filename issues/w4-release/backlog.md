# W4: Release

> Make Splinter installable and learnable by someone who is not Yago.

## Goal

A new author installs the daemon and SDK, starts from the template and gets a bar.

## Scope

- AUR and npm packages, shell template, author docs.

## Decisions

- Daemon and SDK share one version until authors need otherwise.

## Exit criteria

- [ ] The daemon installs from the AUR and the SDK from npm.
- [ ] The template builds against the published packages.
- [ ] The first-bar guide and extension recipes match the shipped behaviour.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [W4-01](done/2026-12-18-w4-01-version-policy-check.md) Version policy check — `c1`, done
- [x] [W4-02](done/2026-12-26-w4-02-npm-package-contents.md) NPM package contents — `c1`, done
- [ ] [W4-03](w4-03-aur-package.md) AUR package — `c2`, prepared and merged, ready-for-human (tag, AUR account)
- [ ] [W4-04](w4-04-shell-template.md) Shell template — `c1`, `live-session`, merged, ready-for-human (after W4-07)
- [ ] [W4-05](w4-05-first-bar-guide.md) First bar guide — `c2`, `live-session`, merged, ready-for-human (after W4-07)
- [ ] [W4-06](w4-06-extension-recipes-and-plugin-protocol.md) Extension recipes and plugin protocol — `c2`, `live-session`, merged, ready-for-human
- [ ] [W4-07](w4-07-first-release.md) First release — `human`, `live-session`, ready-for-human
- [x] [W4-08](done/2026-12-26-w4-08-split-generated-ipc-types-by-domain.md) Split generated IPC types by domain — `c2`, done

## Later

Not filed as issues, from `docs/roadmap.md`:

- Wi-Fi connect and VPN (re-check nmrs)
- Bluetooth pairing agent
- Per-monitor DDC brightness
- niri
- Plugin config access
- Performance pass, late Wave 3 or Wave 4: GPU renderer and its memory, CPU frame times of the merged shape (see D-11)
