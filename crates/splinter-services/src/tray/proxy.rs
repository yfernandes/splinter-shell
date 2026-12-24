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

/// The item's `Menu` property is the object path of its dbusmenu. Read when a menu is opened.
#[proxy(interface = "org.kde.StatusNotifierItem")]
pub trait StatusNotifierItemMenu {
    /// Menu property
    #[zbus(property)]
    fn menu(&self) -> zbus::Result<zbus::OwnedObjectPath>;
}

/// A layout node as `GetLayout` sends it: id, properties, children. Each child is a variant that
/// holds another node, so the children stay loose values for [`super::menu`] to read.
pub type Layout = (
    i32,
    std::collections::HashMap<String, zbus::OwnedVariant>,
    Vec<zbus::OwnedVariant>,
);

/// `com.canonical.dbusmenu`, trimmed to what the menu service uses.
///
/// Generated with `zbus-xmlgen session <bus name> /MenuBar` from the live introspection of a
/// test item that implements the interface from libdbusmenu's `dbusmenu.xml` (no real application
/// with a menu was running), then trimmed to what is used. The parameter names and the layout
/// type are the specification's. No default service: it is called on the item's bus name.
#[proxy(interface = "com.canonical.dbusmenu")]
pub trait DBusMenu {
    /// AboutToShow method
    fn about_to_show(&self, id: i32) -> zbus::Result<bool>;

    /// Event method
    fn event(
        &self,
        id: i32,
        event_id: &str,
        data: &zbus::Variant<'_>,
        timestamp: u32,
    ) -> zbus::Result<()>;

    /// GetLayout method
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: &[&str],
    ) -> zbus::Result<(u32, Layout)>;

    /// ItemsPropertiesUpdated signal
    #[zbus(signal)]
    fn items_properties_updated(
        &self,
        updated_props: Vec<(i32, std::collections::HashMap<String, zbus::OwnedVariant>)>,
        removed_props: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;

    /// LayoutUpdated signal
    #[zbus(signal)]
    fn layout_updated(&self, revision: u32, parent: i32) -> zbus::Result<()>;
}
