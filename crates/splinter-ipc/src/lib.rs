//! The bus: envelope v1, channel names, typed schema and the broker.
//!
//! Pure: no I/O, no Wayland, no tokio. The socket server and the JS and Lua bindings sit on
//! top of it. Spec: `docs/architecture.md` → The bus.

pub mod broker;
pub mod channel;
pub mod envelope;
pub mod interest;
pub mod plugin;
pub mod schema;
pub mod secret;
pub mod types;
pub mod ui_state;

pub use envelope::{Envelope, Error, ErrorCode, ErrorPayload, MessageType, VERSION};
