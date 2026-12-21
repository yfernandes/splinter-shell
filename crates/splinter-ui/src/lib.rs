//! Wayland surfaces (SCTK), Blitz documents, the rquickjs host and the Vello renderers.
//!
//! Runs on the main thread inside calloop.
//! Spec: `docs/architecture.md` → Surfaces.

pub mod frames;
pub mod ime;
pub mod input;
pub mod js;
pub mod shm;
