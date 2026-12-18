//! Deserialization types for Hyprland IPC JSON replies and socket2 events.

use serde::Deserialize;

/// Workspace reference embedded in Hyprland `j/monitors` and `j/clients` replies.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkspaceRef {
    /// Workspace identifier.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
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
pub struct Workspace {
    /// Workspace identifier.
    pub id: i64,
    /// Workspace display name.
    pub name: String,
    /// Name of the monitor hosting this workspace.
    pub monitor: String,
    /// Number of windows currently on this workspace.
    #[serde(default)]
    pub windows: u32,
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
