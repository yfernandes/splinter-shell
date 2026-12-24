//! QuickJS-ng (through rquickjs) running a shell's bundle, with host functions that turn a UI
//! library's renderer calls into `DocumentMutator` calls.
//!
//! Rust owns the tree; JS holds nodes as integer ids. The document lives in an
//! `Rc<RefCell<…>>` shared by the host functions and the Wayland loop. JS only runs when Rust
//! calls into it (mount, event dispatch, timers, frames, bus messages, draining microtasks), and never while
//! the loop holds the document, so the host functions' borrows never collide.
//!
//! Time: JS keeps its own timers and `requestAnimationFrame` queue
//! (`packages/sdk/src/dom/host-env.ts`) and tells Rust the next timer deadline and whether it
//! wants a frame. The event loop calls [`JsPage::run_timers`] and [`JsPage::run_frame`].

mod bundle;
mod bus;
mod dom;
mod events;
mod functions;
mod host;
mod page;
#[cfg(test)]
mod svelte_tests;
#[cfg(test)]
mod tests;

pub use bundle::{Bundle, font_context};
pub use bus::Bus;
pub(crate) use dom::{attr_qual, qual};
pub use dom::{transformed_rect, transforms};
pub use page::{JsPage, new_document};

type JsResult<T> = Result<T, String>;
