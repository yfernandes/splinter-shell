//! Deserialization types for Hyprland IPC JSON replies and socket2 events.

use serde::Deserialize;

/// The id published for a workspace that Hyprland gives none.
///
/// Since 0.57 only numbered workspaces have an id. Named and special ones have just their name, and
/// the channels need a number that is unique, stays the same and is negative, as Hyprland's own were
/// before. So it is made from the name (FNV-1a), below the ids that older versions use.
pub fn id_from_name(name: &str) -> i64 {
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    -100_000 - i64::from(hash)
}

/// Workspace reference embedded in Hyprland `j/monitors` and `j/clients` replies.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "WorkspaceRefReply")]
pub struct WorkspaceRef {
    /// Workspace identifier.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
}

/// [`WorkspaceRef`] as Hyprland writes it.
#[derive(Deserialize)]
struct WorkspaceRefReply {
    id: Option<i64>,
    name: String,
}

impl From<WorkspaceRefReply> for WorkspaceRef {
    fn from(reply: WorkspaceRefReply) -> Self {
        Self {
            id: reply.id.unwrap_or_else(|| id_from_name(&reply.name)),
            name: reply.name,
        }
    }
}

/// Monitor entry from a Hyprland `j/monitors` reply.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Monitor {
    /// Monitor identifier.
    pub id: i64,
    /// Connector name of the monitor.
    pub name: String,
    /// Workspace currently active on this monitor.
    #[serde(rename = "activeWorkspace")]
    pub active_workspace: WorkspaceRef,
    /// Whether this monitor currently has focus.
    pub focused: bool,
}

/// Workspace entry from a Hyprland `j/workspaces` reply.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "WorkspaceReply")]
pub struct Workspace {
    /// Workspace identifier.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
    /// Name of the monitor hosting this workspace.
    pub monitor: String,
    /// Number of windows currently on this workspace.
    pub windows: u32,
}

/// [`Workspace`] as Hyprland writes it.
#[derive(Deserialize)]
struct WorkspaceReply {
    id: Option<i64>,
    name: String,
    monitor: String,
    #[serde(default)]
    windows: u32,
}

impl From<WorkspaceReply> for Workspace {
    fn from(reply: WorkspaceReply) -> Self {
        Self {
            id: reply.id.unwrap_or_else(|| id_from_name(&reply.name)),
            name: reply.name,
            monitor: reply.monitor,
            windows: reply.windows,
        }
    }
}

/// Client window entry from a Hyprland `j/clients` reply.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Client {
    /// Window address.
    pub address: String,
    /// Window class identifier.
    pub class: String,
    /// Window title text.
    pub title: String,
    /// Workspace containing this window.
    pub workspace: WorkspaceRef,
    /// Identifier of the monitor hosting this window.
    #[serde(default)]
    pub monitor: i64,
    /// Whether the window is currently mapped.
    #[serde(default = "default_true")]
    pub mapped: bool,
    /// Whether the window is floating.
    #[serde(default)]
    pub floating: bool,
    /// Process identifier of the client.
    #[serde(default)]
    pub pid: i64,
}

fn default_true() -> bool {
    true
}

/// Typed Hyprland socket2 event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Focused workspace changed.
    Workspace {
        /// Name of the newly active workspace.
        name: String,
    },
    /// Focused monitor and its active workspace changed.
    FocusedMon {
        /// Name of the focused monitor.
        monitor: String,
        /// Name of the active workspace on that monitor.
        workspace: String,
    },
    /// Active window changed.
    ActiveWindow {
        /// Active window class.
        class: String,
        /// Active window title.
        title: String,
    },
    /// A window was opened.
    OpenWindow {
        /// Window address.
        address: String,
        /// Workspace name.
        workspace: String,
        /// Window class.
        class: String,
        /// Window title.
        title: String,
    },
    /// A window was closed.
    CloseWindow {
        /// Window address.
        address: String,
    },
    /// A workspace was created.
    CreateWorkspace {
        /// Workspace name.
        name: String,
    },
    /// A workspace was created, with its id (`createworkspacev2`).
    CreateWorkspaceV2 {
        /// Workspace id.
        id: i64,
        /// Workspace name.
        name: String,
    },
    /// A window moved to another workspace.
    MoveWindow {
        /// Window address.
        address: String,
        /// Name of the workspace it moved to.
        workspace: String,
    },
    /// A workspace was destroyed.
    DestroyWorkspace {
        /// Workspace name.
        name: String,
    },
    /// A monitor was added.
    MonitorAdded {
        /// Monitor name.
        name: String,
    },
    /// A monitor was added, with its id (`monitoraddedv2`).
    MonitorAddedV2 {
        /// Monitor id.
        id: i64,
        /// Monitor name.
        name: String,
    },
    /// A monitor was removed.
    MonitorRemoved {
        /// Monitor name.
        name: String,
    },
    /// Unrecognized socket2 event.
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed from Hyprland 0.57.2: a named, a numbered and a special workspace.
    #[test]
    fn workspaces_without_an_id_get_one_from_their_name() {
        let list: Vec<Workspace> = serde_json::from_str(
            r#"[{"address":"meeting","type":"normal","name":"meeting","monitor":"DP-1","windows":1},
                {"address":"2","id":2,"type":"normal","name":"2","monitor":"DP-1","windows":0},
                {"address":"special:magic","type":"special","name":"special:magic","monitor":"DP-1","windows":0}]"#,
        )
        .unwrap();
        assert_eq!(list[1].id, 2);
        assert!(list[0].id < 0 && list[2].id < 0);
        assert_ne!(list[0].id, list[2].id);

        // The other replies and the events arrive at the same id.
        let client: WorkspaceRef =
            serde_json::from_str(r#"{"address":"meeting","type":"normal","name":"meeting"}"#)
                .unwrap();
        assert_eq!(client.id, list[0].id);
        assert_eq!(client.id, id_from_name("meeting"));
    }

    #[test]
    fn an_id_from_older_versions_is_kept() {
        let old: WorkspaceRef = serde_json::from_str(r#"{"id":-1337,"name":"meeting"}"#).unwrap();
        assert_eq!(old.id, -1337);
    }
}
