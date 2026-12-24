//! `splinter-shell`: runs a shell (`splinter-shell [SHELL]`) or talks to a running one
//! (`splinter-shell ctl`).
//!
//! Owns config and Lua, the plugin supervisor and the wiring between threads.
//! Spec: `docs/sdk.md` → CLI, `docs/config.md`.

mod cli;
mod ctl;
// Parts of the config API serve later tasks (reload, Lua, ctl).
#[allow(dead_code, unused_imports)]
mod config;
mod log;
mod lua;
mod plugins;
mod reload;
mod run;

use std::process::ExitCode;

fn main() -> ExitCode {
    // The daemon starts this binary again as its PAM helper. Before anything else, so that the
    // helper holds nothing but its socket.
    if splinter_services::auth::child::requested(std::env::args_os()) {
        splinter_services::auth::child::main();
    }
    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(err) => {
            eprintln!("splinter-shell: {err}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    match command {
        cli::Command::Help => println!("{}", cli::USAGE),
        cli::Command::Version => println!("splinter-shell {}", env!("CARGO_PKG_VERSION")),
        cli::Command::Ctl(args) => {
            if let Err(err) = ctl::run(&args) {
                eprintln!("splinter-shell: {err}");
                return ExitCode::FAILURE;
            }
        }
        cli::Command::Run { shell } => {
            if let Err(err) = run::run(&shell) {
                tracing::error!("{err}");
                eprintln!("splinter-shell: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
