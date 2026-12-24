//! D-Bus proxy for NetworkManager's Wi-Fi device.
//!
//! Generated with `zbus-xmlgen 6.0.2` from the live system bus:
//!
//! ```text
//! zbus-xmlgen system org.freedesktop.NetworkManager /org/freedesktop/NetworkManager/Devices/<wifi>
//! ```
//!
//! Trimmed to `RequestScan`, the only call the service makes. Everything else it needs arrives
//! through the ObjectManager at `/org/freedesktop` and `PropertiesChanged`, so no other proxy is
//! kept. The default service and path are not used: the service points the proxy at the daemon's
//! unique name, so a call can never start NetworkManager.

use zbus::proxy;

#[proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
pub trait Wireless {
    /// RequestScan method
    fn request_scan(
        &self,
        options: std::collections::HashMap<&str, &zbus::Variant<'_>>,
    ) -> zbus::Result<()>;
}
