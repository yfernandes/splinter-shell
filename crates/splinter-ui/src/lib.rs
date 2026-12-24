//! Wayland surfaces (SCTK), Blitz documents, the rquickjs host and the Vello renderers.
//!
//! Runs on the main thread, on the caller's calloop loop: see [`App`].
//! Spec: `docs/architecture.md` → Surfaces.

mod app;
mod backend;
mod crash;
mod fractional;
mod frames;
mod headless;
mod ime;
mod input;
mod js;
mod lock;
mod merged_shape;
mod outline;
mod outputs;
mod popup;
mod reload;
mod scale;
mod seat;
mod shm;
mod struts;
mod surface;
mod surface_commands;
mod surfaces;
mod text_input;
mod timers;
mod wayland;

pub use app::{App, AppConfig};
pub use backend::Renderer;
pub use blitz_dom::FontContext;
pub use headless::Headless;
pub use js::{Bundle, font_context};
pub use reload::DevReload;
pub use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
pub use surface::{InputRegion, SurfaceSpec};
pub use surfaces::{OutputSlot, SurfaceConfig, creation_order, placements};
