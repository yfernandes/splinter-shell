//! D-Bus proxy for `org.mpris.MediaPlayer2.Player`.
//!
//! Generated with `zbus-xmlgen 6.0.2` from live introspection of a player on a session bus:
//!
//! ```text
//! zbus-xmlgen session org.mpris.MediaPlayer2.<name> /org/mpris/MediaPlayer2
//! ```
//!
//! No real player was on the bus when this was written, so the player was a small mock that
//! implements the interface from the MPRIS spec. Trimmed to what the service uses. The default
//! service is not used: the service points each proxy at the player's unique name, so a call can
//! never make the bus start a player that has gone.

use zbus::proxy;

#[proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
pub trait Player {
    /// PlayPause method
    fn play_pause(&self) -> zbus::Result<()>;

    /// Next method
    fn next(&self) -> zbus::Result<()>;

    /// Previous method
    fn previous(&self) -> zbus::Result<()>;

    /// Seek method
    fn seek(&self, offset: i64) -> zbus::Result<()>;

    /// Seeked signal
    #[zbus(signal)]
    fn seeked(&self, position: i64) -> zbus::Result<()>;

    /// Metadata property
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<std::collections::HashMap<String, zbus::OwnedVariant>>;

    /// PlaybackStatus property
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;

    /// Position property
    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;

    /// Rate property
    #[zbus(property)]
    fn rate(&self) -> zbus::Result<f64>;
}
