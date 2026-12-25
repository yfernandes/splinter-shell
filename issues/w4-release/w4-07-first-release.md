---
id: w4-07-first-release
title: W4-07 First release
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w4-release, human, live-session, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W4-01](../w4-release/w4-01-version-policy-check.md) Version policy check; [W4-02](../w4-release/w4-02-npm-package-contents.md) NPM package contents; [W4-03](../w4-release/w4-03-aur-package.md) AUR package; [W4-04](../w4-release/w4-04-shell-template.md) Shell template; [W4-05](../w4-release/w4-05-first-bar-guide.md) First bar guide; [W4-06](../w4-release/w4-06-extension-recipes-and-plugin-protocol.md) Extension recipes and plugin protocol

## Objective

Tag and publish the daemon and the SDK.

Files:

- Git tag, npm package, AUR package

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: publishing is public and needs credentials
- Verify with: manual: install both on a clean machine and run the template
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w4-07-first-release` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `npm install` and the AUR package give a working template shell
- [ ] Release notes list the known Blitz gaps

## References

- `docs/roadmap.md` → Wave 4


## Notes

Prepared by Claude, 2026-12-24. Nothing is tagged or published.

## Steps for Yago

In this order; npm and AUR versions can't be taken back and reused.

1. Decide the licence (W4-02). Claude can then add it to the repository, both npm packages and the PKGBUILD.
2. Do the live checks of W3 and W4-06, so that the release is something you have used.
3. From a clean, pushed `master`, with everything green:

   ```sh
   cd ~/Projects/personal/incubating/caelestia-zig/splinter
   git status && cargo test --workspace && bun install --frozen-lockfile && bun run test && bun run test:pack
   ```

4. Tag. The PKGBUILD downloads this tag, so the repository must be public by then:

   ```sh
   git tag -a v0.1.0 -m "Splinter 0.1.0" && git push origin v0.1.0
   ```

5. npm, the SDK first because the Svelte package needs it. The scope needs an npm organisation
   called `splinter-shell` on your account. Look at the dry run before the real one:

   ```sh
   npm login
   bun run build
   npm publish --dry-run -w packages/sdk -w packages/svelte
   npm publish -w packages/sdk && npm publish -w packages/svelte
   ```

6. AUR: the steps in W4-03 (checksums, clean chroot, namcap, push).
7. GitHub release with the notes below: `gh release create v0.1.0 --title "Splinter 0.1.0" --notes-file <file>`.
8. Prove it: on a clean machine or user, install the AUR package, copy `templates/shell`,
   `bun install && bun run build`, start it. Then remove the "Until the packages are on npm" notes
   from the guide and the template README (Claude can do this) and close W4-04, W4-05 and this issue.

## Release notes draft

> # Splinter 0.1.0
>
> The first release. Splinter runs a desktop shell written in TypeScript and Svelte on Wayland,
> without a browser: Rust services on a typed bus, and a DOM drawn by Blitz.
>
> - **`splinter-shell`** (AUR): the host, with `splinter-shell ctl` for scripts and key binds.
> - **`@splinter-shell/sdk`**: the bus client and generated channel types.
> - **`@splinter-shell/svelte`**: the Svelte renderer and Vite preset.
>
> Start with the template in `templates/shell` and the guide `docs/guide/first-bar.md`. Extend a
> shell with Lua or plugins: `docs/guide/extension-recipes.md`.
>
> **Early software.** Developed and tested on one laptop with CachyOS (Arch-based) and Hyprland 0.57. The bus
> and the SDK can change in any 0.x release. Keep another way to log in and unlock while you try the
> lock screen, the greeter or the polkit agent.
>
> ## Known gaps against a browser
>
> The page is drawn by Blitz, not a browser engine. With workarounds, in
> `docs/dom-elements-and-gaps.md` and `docs/sdk.md`:
>
> - No local images by path: `<img src="/…">` and `url(/…)` draw nothing and fire no event.
> - Inline SVG draws only `<path>`, and `var()` doesn't work in `stroke` or `fill`.
> - No `filter` or `backdrop-filter`, and no `writing-mode`.
> - No `ResizeObserver`, `IntersectionObserver`, `getComputedStyle`, `offsetWidth` and similar, or
>   `scrollIntoView`. `getBoundingClientRect()` works.
> - No hover media queries, `transitionend`, `animationend` or capture phase, and `preventDefault()`
>   doesn't stop default actions.
> - No `Intl`, so `toLocaleString` and its relatives ignore their options.
> - No `fetch`, WebGL or canvas.
> - A negative `z-index` covers its parent's text.
> - A visually hidden `<input>` is still drawn.

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:07.705Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.705Z -->

- 2026-12-17T02:54:07.761Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:07.761Z -->

<!-- docket:task-log:end -->
