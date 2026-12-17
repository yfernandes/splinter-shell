//! `splinter`: runs a shell (`splinter [SHELL]`) or talks to a running one (`splinter ctl`).
//!
//! Owns config and Lua, the plugin supervisor and the wiring between threads.
//! Spec: `docs/sdk.md` → CLI, `docs/config.md`.

// Nothing reads the config yet; W0-16 and the wiring tasks do.
#[allow(dead_code, unused_imports)]
mod config;

fn main() {
    eprintln!(
        "splinter {}: not implemented yet",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(1);
}
