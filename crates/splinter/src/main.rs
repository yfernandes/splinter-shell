//! `splinter`: runs a shell (`splinter [SHELL]`) or talks to a running one (`splinter ctl`).
//!
//! Owns config and Lua, the plugin supervisor and the wiring between threads.
//! Spec: `docs/sdk.md` → CLI, `docs/config.md`.

fn main() {
    eprintln!(
        "splinter {}: not implemented yet",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(1);
}
