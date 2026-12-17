# Merged shape prototype

Throwaway code behind D-12 (2026-12-17): can Vello CPU draw Caelestia's metaball? It finds the merged
outline with adaptive marching squares over the shader's distance function, then fills it as a path.

Laptop (Ryzen 7 5825U), four panels sliding out of a frame, median of 60 frames, release build:

| Per frame                     | 1920×1200, scale 1 | 3840×2160, scale 2 |
| ----------------------------- | ------------------ | ------------------ |
| Outline in Rust               | 3.1 ms             | 3.0 ms             |
| Vello CPU fill, one thread    | 1.3 ms             | 4.9 ms             |
| Outline in QuickJS            | 82 ms              | 81 ms              |
| Per pixel in Rust, one thread | 163 ms             | 584 ms             |

Against the per-pixel version, at most 27 pixels differed by more than 25% in the frames compared.

Not covered: Blitz, panel content, a live surface, the shader's border narrowing, exclusion masks,
and squash and stretch. Run with `cargo run --release`; it writes two PNG frames.
