---
id: w4-03-aur-package
title: W4-03 AUR package
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, c2, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-34](../w3-parity/w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate

Decided 2026-12-17, see `docs/roadmap.md`: [D-05](../decisions/done/2026-12-17-d-05-github-repository-names.md) GitHub repository names.

Port from:

- `../zig-shell/packaging/aur/PKGBUILD`
- `../zig-shell/docs/packaging.md`

## Objective

Package the daemon for Arch.

Files:

- `packaging/aur/PKGBUILD`
- `packaging/aur/.SRCINFO`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: runtime dependencies have to be found from the binary
- Verify with: `cd packaging/aur && makepkg --printsrcinfo && namcap PKGBUILD`
- Escalate if: the build needs network access during `build()`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-03-aur-package` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The package is `splinter-shell` and installs `/usr/bin/splinter-shell` (D-05)
- [ ] Before starting: AUR account registration was closed on 2026-12-17. If it still is, ship the PKGBUILD in the repository only and note it here
- [ ] Builds in a clean chroot
- [x] Optional tools (power-profiles-daemon) are `optdepends`
- [ ] Installs the binary, licence and `splinter/shells` directory
- [ ] `cd packaging/aur && makepkg --printsrcinfo && namcap PKGBUILD` passes

## Steps for Yago

Part of the release, in order. Nothing is published yet.

1. Licence: once it is decided and in the repository, set `license=('...')` and add `install -Dm644 LICENSE -t "$pkgdir/usr/share/licenses/$pkgname"` to `package()`. Claude can do this.
2. Push the tag `v0.1.0`. In `packaging/aur`: `updpkgsums`, delete the two comments about the missing tag, set the `# Maintainer:` line, `makepkg --printsrcinfo > .SRCINFO`, commit.
3. Clean chroot build and namcap (both need root):
   ```sh
   sudo pacman -S --needed devtools namcap
   cd ~/Projects/personal/incubating/caelestia-zig/splinter/packaging/aur && pkgctl build .
   namcap PKGBUILD splinter-shell-0.1.0-1-x86_64.pkg.tar.zst
   ```
4. Open https://aur.archlinux.org/register in a browser. If registration is open: account, SSH key, then `git clone ssh://aur@aur.archlinux.org/splinter-shell.git`, copy PKGBUILD and .SRCINFO in, commit, push. If it is closed, the PKGBUILD stays in the repository only.

## References

- `docs/roadmap.md` → Wave 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 23:55 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T23:55:06.644Z kind=comment -->

Prepared and merged, nothing published. makepkg built and packaged a local archive without root; check() passed before the last change to the build flags. Rebuild once more after the Lua tasks, which add a C dependency. Needs options=(!lto): makepkg's LTO breaks the link. AUR registration page is behind a bot check, so its state on 2026-12-24 is unknown; the name splinter-shell was free. Not run: clean chroot (root), namcap (not installed). Blocked by the licence. RUSTUP_TOOLCHAIN=stable, from the Arch guidelines, makes rustup fetch the stable toolchain on machines that use rustup.

#### 2026-12-25 02:58 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T02:58:23.857Z kind=comment -->

Rebuilt the package from master 37780e2 (source tarball compared with `git archive`: identical), after the Lua tasks. makepkg finished without root: build, check() (1790 tests passed, 0 failed, 4 ignored) and package(). Result: splinter-shell-0.1.0-1-x86_64.pkg.tar.zst, 18 MB, with /usr/bin/splinter-shell (56 MB) and an empty /usr/share/splinter/shells. The binary starts (`--version` prints 0.1.0) and every library it links directly is covered by `depends`; Lua adds no runtime library. The local PKGBUILD differed from the repository's only in the source line and RUSTUP_TOOLCHAIN (1.100.0 instead of stable, to avoid a toolchain download). makepkg ran with -d, so it did not check dependencies. Still not run: clean chroot (needs root), namcap (not installed). No licence file until the licence is decided. Build folder deleted.

#### 2026-12-26 22:15 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T22:15:12.628Z kind=comment -->

Licence step done in the working tree, not committed yet: license=('GPL-3.0-only'), LICENSE installed under /usr/share/licenses/splinter-shell, .SRCINFO regenerated. The package was not rebuilt after this change.

### History

- 2026-12-17T02:54:07.297Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.297Z -->

- 2026-12-17T02:54:07.350Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:07.350Z -->

- 2026-12-17T18:19:32.376Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.376Z -->

- 2026-12-24T23:00:46.747Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T23:00:46.747Z -->

- 2026-12-24T23:55:06.703Z — claude released task
<!-- docket:event id=release-2026-12-24T23:55:06.703Z -->

- 2026-12-24T23:55:06.762Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T23:55:06.762Z -->

<!-- docket:task-log:end -->
