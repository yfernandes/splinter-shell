//! System services: one module per subsystem, on the services (tokio) and PipeWire threads.
//!
//! Spec: `docs/services.md`. Crate picks: `docs/dependencies.md`.

pub mod apps;
pub mod audio;
pub mod auth;
pub mod bluetooth;
pub mod brightness;
pub mod ctx;
pub mod dev;
pub mod fs;
pub mod greetd;
pub mod hyprland;
pub mod icons;
pub mod image;
pub mod mpris;
pub mod network;
pub mod notifications;
mod outbox;
pub mod polkit;
pub mod power;
pub mod runtime;
pub mod session;
pub mod socket;
pub mod sysstat;
#[cfg(test)]
mod test_log;
pub mod tray;
