//! Shell manifest and user config. Spec: `docs/config.md`.

pub mod load;
pub mod merge;
pub mod packages;
pub mod paths;
mod types;
mod validate;

pub use types::{
    Anchor, Config, InputMode, KeyboardMode, Layer, LogLevel, PartialConfig, PartialPlugin,
    PartialSurface, Plugin, PluginSettings, Renderer, Surface, SurfaceKind,
};
pub use validate::{ConfigError, is_valid_app_id};
