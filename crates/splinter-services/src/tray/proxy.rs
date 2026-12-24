//! D-Bus proxies for the StatusNotifier watcher and items, on zbus 6.
//!
//! The watcher proxy was generated from the live session bus:
//!
//! ```text
//! zbus-xmlgen session org.kde.StatusNotifierWatcher /StatusNotifierWatcher
//! ```
//!
//! No item was running while this was written, so the item proxy comes from the
//! StatusNotifierItem specification and the interface in `system-tray`'s own
//! `notifier_item_proxy.rs`. Both are trimmed to what the service calls.
//!
//! Neither has a default service. The watcher is called on its owner's unique name, so a call can
//! never start a watcher that isn't running; items are called on the bus name they registered.

use zbus::proxy;

#[proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
pub trait StatusNotifierWatcher {
    /// RegisterStatusNotifierHost method
    fn register_status_notifier_host(&self, service: &str) -> zbus::Result<()>;

    /// RegisteredStatusNotifierItems property
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> zbus::Result<Vec<String>>;
}

#[proxy(interface = "org.kde.StatusNotifierItem")]
pub trait StatusNotifierItem {
    /// Activate method
    fn activate(&self, x: i32, y: i32) -> zbus::Result<()>;

    /// SecondaryActivate method
    fn secondary_activate(&self, x: i32, y: i32) -> zbus::Result<()>;
}
