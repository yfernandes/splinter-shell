//! Channel name and subscription pattern validation.

/// Returns `true` if `channel` is a valid exact channel name.
///
/// Channel names are dot-separated segments (`service.topic` or `ext.plugin-name.topic`).
/// Each segment must be non-empty, start with `a-z` or `0-9`, and contain only
/// `a-z`, `0-9`, `_`, or `-`.
pub fn is_valid_channel(channel: &str) -> bool {
    if channel.is_empty() {
        return false;
    }
    channel.split('.').all(is_valid_segment)
}

/// Returns `true` if `pattern` is a valid subscription pattern.
///
/// A subscription pattern is either an exact channel name or a valid exact
/// channel prefix followed by `.*`.
pub fn is_valid_subscription(pattern: &str) -> bool {
    match pattern.strip_suffix(".*") {
        Some(prefix) => is_valid_channel(prefix),
        None => is_valid_channel(pattern),
    }
}

fn is_valid_segment(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !matches!(first, b'a'..=b'z' | b'0'..=b'9') {
        return false;
    }
    bytes.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::{is_valid_channel, is_valid_subscription};

    #[test]
    fn channel_names_are_dotted_snake_case_paths() {
        assert!(is_valid_channel("hyprland.workspaces"));
        assert!(is_valid_channel("audio.sink.default"));
        assert!(is_valid_channel("audio.set_volume"));
        assert!(is_valid_channel("network.wifi-aps"));
        assert!(is_valid_channel("ext.my-plugin.status"));

        assert!(!is_valid_channel("audio.setVolume"));
        assert!(!is_valid_channel(""));
        assert!(!is_valid_channel(".hyprland"));
        assert!(!is_valid_channel("hyprland."));
        assert!(!is_valid_channel("hyprland..workspaces"));
        assert!(!is_valid_channel("Hyprland.workspaces"));
        assert!(!is_valid_channel("_hyprland.workspaces"));
        assert!(!is_valid_channel("-hyprland.workspaces"));
        assert!(!is_valid_channel("hyprland._workspaces"));
        assert!(!is_valid_channel("hyprland.-workspaces"));
        assert!(!is_valid_channel("hyprland.*"));
        assert!(!is_valid_channel("hyprland.*.active"));
        assert!(!is_valid_channel("*"));
    }

    #[test]
    fn subscription_patterns_allow_trailing_wildcard() {
        assert!(is_valid_subscription("hyprland.workspaces"));
        assert!(is_valid_subscription("hyprland.*"));
        assert!(is_valid_subscription("ext.my-plugin.*"));

        assert!(!is_valid_subscription("Hyprland.*"));
        assert!(!is_valid_subscription("hyprland.*.active"));
        assert!(!is_valid_subscription("*"));
        assert!(!is_valid_subscription(".*"));
        assert!(!is_valid_subscription("hyprland..*"));
        assert!(!is_valid_subscription("hyprland.*.*"));
    }
}
