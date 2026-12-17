//! Built-in `apps.*` channel payload types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::shell::OkReply;
use super::{CommandSpec, EventSpec, command, event};

pub(super) const EVENTS: &[EventSpec] = &[event::<Vec<AppEntry>>("apps.list")];

pub(super) const COMMANDS: &[CommandSpec] =
    &[command::<AppsLaunchArgs, OkReply>("apps.launch")];

/// Desktop application entry published on `apps.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct AppEntry {
    /// Desktop entry identifier (for example `"firefox.desktop"`).
    pub id: String,
    /// Display name of the application.
    pub name: String,
    /// Command line used to launch the application.
    pub exec: String,
    /// Recorded launch count used for sorting.
    pub frequency: i64,
    /// Optional short description of the application.
    #[serde(default)]
    pub comment: Option<String>,
    /// Optional resolved icon path or icon name.
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional generic application category name.
    #[serde(default)]
    pub generic_name: Option<String>,
    /// Desktop entry categories.
    pub categories: Vec<String>,
    /// Search keywords associated with the application.
    pub keywords: Vec<String>,
}

/// Arguments for `apps.launch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AppsLaunchArgs {
    /// Desktop entry identifier of the application to launch.
    pub id: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::envelope::ErrorCode;
    use crate::schema::{validate_command, validate_event, validate_reply};

    #[test]
    fn apps_list_event_validates_and_rejects_bad_shapes() {
        let valid = json!([
            {
                "id": "firefox.desktop",
                "name": "Firefox",
                "exec": "firefox %u",
                "frequency": 12,
                "comment": "Web Browser",
                "icon": "/usr/share/icons/firefox.png",
                "generic_name": "Web Browser",
                "categories": ["Network", "WebBrowser"],
                "keywords": ["browser", "internet"]
            },
            {
                "id": "foot.desktop",
                "name": "Foot",
                "exec": "foot",
                "frequency": 0,
                "comment": null,
                "icon": null,
                "generic_name": null,
                "categories": [],
                "keywords": []
            },
            {
                "id": "nvim.desktop",
                "name": "Neovim",
                "exec": "nvim",
                "frequency": 3,
                "categories": ["Utility"],
                "keywords": []
            }
        ]);
        assert!(validate_event("apps.list", &valid).is_ok());

        // Missing required field (`keywords`).
        let missing = json!([{
            "id": "foot.desktop",
            "name": "Foot",
            "exec": "foot",
            "frequency": 0,
            "categories": []
        }]);
        assert_eq!(
            validate_event("apps.list", &missing).unwrap_err().code,
            ErrorCode::InvalidPayload
        );

        // camelCase field name (`genericName`) is rejected.
        let camel = json!([{
            "id": "foot.desktop",
            "name": "Foot",
            "exec": "foot",
            "frequency": 0,
            "genericName": "Terminal",
            "categories": [],
            "keywords": []
        }]);
        assert_eq!(
            validate_event("apps.list", &camel).unwrap_err().code,
            ErrorCode::InvalidPayload
        );
    }

    #[test]
    fn apps_launch_command_and_reply_validate() {
        assert!(validate_command("apps.launch", &json!({ "id": "firefox.desktop" })).is_ok());

        // Wrong type for `id`.
        assert_eq!(
            validate_command("apps.launch", &json!({ "id": 42 }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        // Unknown field.
        assert_eq!(
            validate_command("apps.launch", &json!({ "id": "a", "extra": true }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );

        assert!(validate_reply("apps.launch", &json!({ "ok": true })).is_ok());
        assert_eq!(
            validate_reply("apps.launch", &json!({ "ok": "true" }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
    }
}
