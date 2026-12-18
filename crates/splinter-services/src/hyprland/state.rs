//! Pure Hyprland state reducer and channel payload projections.

use splinter_ipc::schema::hyprland::{
    HyprlandActiveWindow, HyprlandActiveWorkspace, HyprlandClient, HyprlandClientList,
    HyprlandMonitor, HyprlandMonitorList, HyprlandWorkspace, HyprlandWorkspaceList,
};

use super::types::{Client, Event, Monitor, Workspace};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClientRecord {
    address: String,
    class: String,
    title: String,
    workspace_name: String,
}

/// Pure in-memory state of Hyprland monitors, workspaces, clients, and focus.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    workspaces: Vec<HyprlandWorkspace>,
    clients: Vec<ClientRecord>,
    monitors: Vec<HyprlandMonitor>,
    active_workspace_name: String,
    active_window_class: String,
    active_window_title: String,
    focused_monitor_name: String,
}

impl State {
    /// Creates an empty Hyprland state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the monitor list from a `j/monitors` reply and updates focus state.
    pub fn ingest_monitors(&mut self, monitors: &[Monitor]) -> bool {
        let next_monitors: Vec<HyprlandMonitor> = monitors
            .iter()
            .map(|m| HyprlandMonitor {
                id: m.id,
                name: m.name.clone(),
                active_workspace_id: m.active_workspace.id,
                active_workspace_name: m.active_workspace.name.clone(),
                focused: m.focused,
            })
            .collect();

        let mut changed = self.monitors != next_monitors;
        self.monitors = next_monitors;

        if self.monitors.is_empty() {
            if !self.focused_monitor_name.is_empty() || !self.active_workspace_name.is_empty() {
                self.focused_monitor_name.clear();
                self.active_workspace_name.clear();
                changed = true;
            }
            if self.sync_workspace_active_flags() {
                changed = true;
            }
            return changed;
        }

        if let Some(focused) = monitors.iter().find(|m| m.focused) {
            if self.focused_monitor_name != focused.name {
                self.focused_monitor_name = focused.name.clone();
                changed = true;
            }
            if self.active_workspace_name != focused.active_workspace.name {
                self.active_workspace_name = focused.active_workspace.name.clone();
                changed = true;
            }
            if self.sync_workspace_active_flags() {
                changed = true;
            }
        }

        changed
    }

    /// Replaces the workspace list from a `j/workspaces` reply.
    pub fn ingest_workspaces(&mut self, workspaces: &[Workspace]) -> bool {
        let next_workspaces: Vec<HyprlandWorkspace> = workspaces
            .iter()
            .map(|ws| HyprlandWorkspace {
                id: ws.id,
                name: ws.name.clone(),
                monitor: ws.monitor.clone(),
                windows: ws.windows,
                active: ws.name == self.active_workspace_name,
            })
            .collect();

        let mut changed = self.workspaces != next_workspaces;
        self.workspaces = next_workspaces;
        if self.sync_monitor_workspace_ids() {
            changed = true;
        }
        changed
    }

    /// Replaces the mapped client list from a `j/clients` reply.
    pub fn ingest_clients(&mut self, clients: &[Client]) -> bool {
        let next_clients: Vec<ClientRecord> = clients
            .iter()
            .filter(|cl| cl.mapped)
            .map(|cl| ClientRecord {
                address: normalize_address(&cl.address),
                class: cl.class.clone(),
                title: cl.title.clone(),
                workspace_name: cl.workspace.name.clone(),
            })
            .collect();

        if self.clients == next_clients {
            return false;
        }
        self.clients = next_clients;
        true
    }

    /// Applies a parsed socket2 event, returning whether state changed.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::Workspace { name } => self.apply_workspace_switch(name),
            Event::FocusedMon { monitor, workspace } => self.apply_focused_mon(monitor, workspace),
            Event::ActiveWindow { class, title } => self.apply_active_window(class, title),
            Event::OpenWindow {
                address,
                workspace,
                class,
                title,
            } => self.apply_open_window(address, workspace, class, title),
            Event::CloseWindow { address } => self.apply_close_window(address),
            Event::CreateWorkspace { name } => self.apply_create_workspace(name),
            Event::CreateWorkspaceV2 { id, name } => self.apply_create_workspace_v2(*id, name),
            Event::MoveWindow { address, workspace } => self.apply_move_window(address, workspace),
            Event::DestroyWorkspace { name } => self.apply_destroy_workspace(name),
            Event::MonitorAdded { name } => self.apply_monitor_added(name),
            Event::MonitorAddedV2 { id, name } => self.apply_monitor_added_v2(*id, name),
            Event::MonitorRemoved { name } => self.apply_monitor_removed(name),
            Event::Unknown => false,
        }
    }

    /// Switches the active workspace on the focused monitor.
    pub fn apply_workspace_switch(&mut self, name: &str) -> bool {
        let mut changed = false;

        if self.active_workspace_name != name {
            self.active_workspace_name = name.to_owned();
            changed = true;
        }

        if self.sync_workspace_active_flags() {
            changed = true;
        }

        let ws_id = self.known_workspace_id(name);
        if let Some(mon) = self
            .monitors
            .iter_mut()
            .find(|m| m.name == self.focused_monitor_name)
            && set_monitor_workspace(mon, name, ws_id)
        {
            changed = true;
        }

        changed
    }

    /// Updates the focused monitor and its active workspace.
    pub fn apply_focused_mon(&mut self, monitor: &str, workspace: &str) -> bool {
        let mut changed = false;

        if self.focused_monitor_name != monitor {
            self.focused_monitor_name = monitor.to_owned();
            changed = true;
        }
        if self.active_workspace_name != workspace {
            self.active_workspace_name = workspace.to_owned();
            changed = true;
        }
        if self.sync_workspace_active_flags() {
            changed = true;
        }

        let ws_id = self.known_workspace_id(workspace);
        for mon in &mut self.monitors {
            let is_focused = mon.name == monitor;
            if mon.focused != is_focused {
                mon.focused = is_focused;
                changed = true;
            }
            if is_focused && set_monitor_workspace(mon, workspace, ws_id) {
                changed = true;
            }
        }

        changed
    }

    /// Updates the active window class and title.
    pub fn apply_active_window(&mut self, class: &str, title: &str) -> bool {
        if self.active_window_class == class && self.active_window_title == title {
            return false;
        }
        self.active_window_class = class.to_owned();
        self.active_window_title = title.to_owned();
        true
    }

    /// Records a newly opened window if not already tracked.
    pub fn apply_open_window(
        &mut self,
        address: &str,
        workspace: &str,
        class: &str,
        title: &str,
    ) -> bool {
        let norm_addr = normalize_address(address);
        if self.clients.iter().any(|cl| cl.address == norm_addr) {
            return false;
        }

        self.clients.push(ClientRecord {
            address: norm_addr,
            class: class.to_owned(),
            title: title.to_owned(),
            workspace_name: workspace.to_owned(),
        });

        if let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.name == workspace) {
            ws.windows = ws.windows.saturating_add(1);
        }

        true
    }

    /// Removes a closed window by address while preserving client order.
    pub fn apply_close_window(&mut self, address: &str) -> bool {
        let norm_addr = normalize_address(address);
        let Some(pos) = self.clients.iter().position(|cl| cl.address == norm_addr) else {
            return false;
        };

        let removed = self.clients.remove(pos);
        if let Some(ws) = self
            .workspaces
            .iter_mut()
            .find(|ws| ws.name == removed.workspace_name)
        {
            ws.windows = ws.windows.saturating_sub(1);
        }

        true
    }

    /// Adds a workspace if no workspace with the same name exists.
    pub fn apply_create_workspace(&mut self, name: &str) -> bool {
        if self.workspaces.iter().any(|ws| ws.name == name) {
            return false;
        }

        self.workspaces.push(HyprlandWorkspace {
            id: 0,
            name: name.to_owned(),
            monitor: String::new(),
            windows: 0,
            active: name == self.active_workspace_name,
        });
        true
    }

    /// Adds a workspace with its id, or fills in the id of one `createworkspace` added.
    pub fn apply_create_workspace_v2(&mut self, id: i64, name: &str) -> bool {
        let mut changed = match self.workspaces.iter_mut().find(|ws| ws.name == name) {
            Some(ws) if ws.id == id => false,
            Some(ws) => {
                ws.id = id;
                true
            }
            None => {
                self.workspaces.push(HyprlandWorkspace {
                    id,
                    name: name.to_owned(),
                    monitor: String::new(),
                    windows: 0,
                    active: name == self.active_workspace_name,
                });
                true
            }
        };
        if self.sync_monitor_workspace_ids() {
            changed = true;
        }
        changed
    }

    /// Moves a tracked window to another workspace and updates both window counts.
    pub fn apply_move_window(&mut self, address: &str, workspace: &str) -> bool {
        let norm_addr = normalize_address(address);
        let Some(client) = self.clients.iter_mut().find(|cl| cl.address == norm_addr) else {
            return false;
        };
        if client.workspace_name == workspace {
            return false;
        }
        let old = std::mem::replace(&mut client.workspace_name, workspace.to_owned());

        for ws in &mut self.workspaces {
            if ws.name == old {
                ws.windows = ws.windows.saturating_sub(1);
            } else if ws.name == workspace {
                ws.windows = ws.windows.saturating_add(1);
            }
        }
        true
    }

    /// Removes a workspace by name while preserving workspace order.
    pub fn apply_destroy_workspace(&mut self, name: &str) -> bool {
        let Some(pos) = self.workspaces.iter().position(|ws| ws.name == name) else {
            return false;
        };

        self.workspaces.remove(pos);
        true
    }

    /// Adds a monitor if no monitor with the same name exists.
    pub fn apply_monitor_added(&mut self, name: &str) -> bool {
        if self.monitors.iter().any(|m| m.name == name) {
            return false;
        }

        self.monitors.push(HyprlandMonitor {
            id: 0,
            name: name.to_owned(),
            active_workspace_id: 0,
            active_workspace_name: String::new(),
            focused: false,
        });
        true
    }

    /// Adds a monitor with its id, or fills in the id of one `monitoradded` added.
    pub fn apply_monitor_added_v2(&mut self, id: i64, name: &str) -> bool {
        match self.monitors.iter_mut().find(|m| m.name == name) {
            Some(mon) if mon.id == id => false,
            Some(mon) => {
                mon.id = id;
                true
            }
            None => {
                self.monitors.push(HyprlandMonitor {
                    id,
                    name: name.to_owned(),
                    active_workspace_id: 0,
                    active_workspace_name: String::new(),
                    focused: false,
                });
                true
            }
        }
    }

    /// Removes a monitor by name while preserving monitor order.
    pub fn apply_monitor_removed(&mut self, name: &str) -> bool {
        let Some(pos) = self.monitors.iter().position(|m| m.name == name) else {
            return false;
        };

        self.monitors.remove(pos);
        true
    }

    /// Returns the `hyprland.workspaces` channel payload.
    pub fn workspaces(&self) -> HyprlandWorkspaceList {
        HyprlandWorkspaceList {
            workspaces: self.workspaces.clone(),
        }
    }

    /// Returns the `hyprland.active_workspace` channel payload.
    pub fn active_workspace(&self) -> HyprlandActiveWorkspace {
        let (id, monitor) = self
            .workspaces
            .iter()
            .find(|ws| ws.active)
            .map(|ws| (ws.id, ws.monitor.clone()))
            .unwrap_or((0, String::new()));

        HyprlandActiveWorkspace {
            id,
            name: self.active_workspace_name.clone(),
            monitor,
        }
    }

    /// Returns the `hyprland.clients` channel payload.
    pub fn clients(&self) -> HyprlandClientList {
        let clients = self
            .clients
            .iter()
            .map(|cl| HyprlandClient {
                address: cl.address.clone(),
                class: cl.class.clone(),
                title: cl.title.clone(),
                workspace_id: self.find_workspace_id(&cl.workspace_name),
                workspace_name: cl.workspace_name.clone(),
            })
            .collect();

        HyprlandClientList { clients }
    }

    /// Returns the `hyprland.monitors` channel payload.
    pub fn monitors(&self) -> HyprlandMonitorList {
        HyprlandMonitorList {
            monitors: self.monitors.clone(),
        }
    }

    /// Returns the `hyprland.active_window` channel payload.
    pub fn active_window(&self) -> HyprlandActiveWindow {
        HyprlandActiveWindow {
            class: self.active_window_class.clone(),
            title: self.active_window_title.clone(),
        }
    }

    fn find_workspace_id(&self, name: &str) -> i64 {
        self.workspaces
            .iter()
            .find(|ws| ws.name == name)
            .map(|ws| ws.id)
            .unwrap_or(0)
    }

    /// The id of a workspace by name, if known with a real id (`createworkspace` leaves 0).
    fn known_workspace_id(&self, name: &str) -> Option<i64> {
        Some(self.find_workspace_id(name)).filter(|&id| id != 0)
    }

    /// Fills in each monitor's active workspace id from the workspace list.
    fn sync_monitor_workspace_ids(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.monitors.len() {
            let name = &self.monitors[i].active_workspace_name;
            if let Some(id) = self.known_workspace_id(name)
                && self.monitors[i].active_workspace_id != id
            {
                self.monitors[i].active_workspace_id = id;
                changed = true;
            }
        }
        changed
    }

    fn sync_workspace_active_flags(&mut self) -> bool {
        let mut changed = false;
        for ws in &mut self.workspaces {
            let active = ws.name == self.active_workspace_name;
            if ws.active != active {
                ws.active = active;
                changed = true;
            }
        }
        changed
    }
}

/// Points `mon` at workspace `name`. An unknown id keeps the old one if the name is unchanged,
/// so a focus event can't replace a hydrated id with 0.
fn set_monitor_workspace(mon: &mut HyprlandMonitor, name: &str, id: Option<i64>) -> bool {
    let mut changed = false;
    if mon.active_workspace_name != name {
        mon.active_workspace_name = name.to_owned();
        mon.active_workspace_id = id.unwrap_or(0);
        return true;
    }
    if let Some(id) = id
        && mon.active_workspace_id != id
    {
        mon.active_workspace_id = id;
        changed = true;
    }
    changed
}

fn normalize_address(address: &str) -> String {
    if address.starts_with("0x") || address.starts_with("0X") {
        address.to_owned()
    } else {
        format!("0x{address}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hyprland::types::WorkspaceRef;

    fn sample_monitors() -> Vec<Monitor> {
        vec![
            Monitor {
                id: 0,
                name: "DP-1".to_owned(),
                active_workspace: WorkspaceRef {
                    id: 1,
                    name: "1".to_owned(),
                },
                focused: true,
            },
            Monitor {
                id: 1,
                name: "HDMI-A-1".to_owned(),
                active_workspace: WorkspaceRef {
                    id: 2,
                    name: "2".to_owned(),
                },
                focused: false,
            },
        ]
    }

    fn sample_workspaces() -> Vec<Workspace> {
        vec![
            Workspace {
                id: 1,
                name: "1".to_owned(),
                monitor: "DP-1".to_owned(),
                windows: 2,
            },
            Workspace {
                id: 2,
                name: "2".to_owned(),
                monitor: "HDMI-A-1".to_owned(),
                windows: 1,
            },
        ]
    }

    fn sample_clients() -> Vec<Client> {
        vec![
            Client {
                address: "0xaaa".to_owned(),
                class: "kitty".to_owned(),
                title: "shell".to_owned(),
                workspace: WorkspaceRef {
                    id: 1,
                    name: "1".to_owned(),
                },
                monitor: 0,
                mapped: true,
                floating: false,
                pid: 100,
            },
            Client {
                address: "0xbbb".to_owned(),
                class: "firefox".to_owned(),
                title: "docs".to_owned(),
                workspace: WorkspaceRef {
                    id: 2,
                    name: "2".to_owned(),
                },
                monitor: 1,
                mapped: true,
                floating: false,
                pid: 200,
            },
            Client {
                address: "0xccc".to_owned(),
                class: "hidden".to_owned(),
                title: "unmapped".to_owned(),
                workspace: WorkspaceRef {
                    id: 1,
                    name: "1".to_owned(),
                },
                monitor: 0,
                mapped: false,
                floating: false,
                pid: 300,
            },
        ]
    }

    #[test]
    fn ingest_monitors_and_monitors_payload() {
        let mut state = State::new();
        assert!(state.ingest_monitors(&sample_monitors()));

        assert_eq!(
            state.monitors(),
            HyprlandMonitorList {
                monitors: vec![
                    HyprlandMonitor {
                        id: 0,
                        name: "DP-1".to_owned(),
                        active_workspace_id: 1,
                        active_workspace_name: "1".to_owned(),
                        focused: true,
                    },
                    HyprlandMonitor {
                        id: 1,
                        name: "HDMI-A-1".to_owned(),
                        active_workspace_id: 2,
                        active_workspace_name: "2".to_owned(),
                        focused: false,
                    },
                ],
            }
        );
    }

    #[test]
    fn ingest_workspaces_and_active_flag_independent_of_ingest_order() {
        let mut mon_first = State::new();
        assert!(mon_first.ingest_monitors(&sample_monitors()));
        assert!(mon_first.ingest_workspaces(&sample_workspaces()));

        let mut ws_first = State::new();
        assert!(ws_first.ingest_workspaces(&sample_workspaces()));
        assert!(ws_first.ingest_monitors(&sample_monitors()));

        assert_eq!(mon_first.workspaces(), ws_first.workspaces());
        assert_eq!(
            ws_first.workspaces(),
            HyprlandWorkspaceList {
                workspaces: vec![
                    HyprlandWorkspace {
                        id: 1,
                        name: "1".to_owned(),
                        monitor: "DP-1".to_owned(),
                        windows: 2,
                        active: true,
                    },
                    HyprlandWorkspace {
                        id: 2,
                        name: "2".to_owned(),
                        monitor: "HDMI-A-1".to_owned(),
                        windows: 1,
                        active: false,
                    },
                ],
            }
        );
        assert_eq!(
            ws_first.active_workspace(),
            HyprlandActiveWorkspace {
                id: 1,
                name: "1".to_owned(),
                monitor: "DP-1".to_owned(),
            }
        );
    }

    #[test]
    fn ingest_clients_filters_unmapped_and_clients_payload() {
        let mut state = State::new();
        state.ingest_workspaces(&sample_workspaces());
        assert!(state.ingest_clients(&sample_clients()));

        assert_eq!(
            state.clients(),
            HyprlandClientList {
                clients: vec![
                    HyprlandClient {
                        address: "0xaaa".to_owned(),
                        class: "kitty".to_owned(),
                        title: "shell".to_owned(),
                        workspace_id: 1,
                        workspace_name: "1".to_owned(),
                    },
                    HyprlandClient {
                        address: "0xbbb".to_owned(),
                        class: "firefox".to_owned(),
                        title: "docs".to_owned(),
                        workspace_id: 2,
                        workspace_name: "2".to_owned(),
                    },
                ],
            }
        );
    }

    #[test]
    fn rehydration_replaces_lists_without_duplicating_and_reports_no_change() {
        let mut state = State::new();
        assert!(state.ingest_monitors(&sample_monitors()));
        assert!(!state.ingest_monitors(&sample_monitors()));
        assert_eq!(state.monitors().monitors.len(), 2);

        assert!(state.ingest_workspaces(&sample_workspaces()));
        assert!(!state.ingest_workspaces(&sample_workspaces()));
        assert_eq!(state.workspaces().workspaces.len(), 2);

        assert!(state.ingest_clients(&sample_clients()));
        assert!(!state.ingest_clients(&sample_clients()));
        assert_eq!(state.clients().clients.len(), 2);
    }

    #[test]
    fn apply_workspace_switch_updates_workspaces_and_focused_monitor() {
        let mut state = State::new();
        state.ingest_monitors(&sample_monitors());
        state.ingest_workspaces(&sample_workspaces());

        assert!(state.apply_workspace_switch("2"));
        assert!(!state.apply_workspace_switch("2"));

        assert_eq!(
            state.active_workspace(),
            HyprlandActiveWorkspace {
                id: 2,
                name: "2".to_owned(),
                monitor: "HDMI-A-1".to_owned(),
            }
        );
        assert_eq!(state.monitors().monitors[0].active_workspace_id, 2);
        assert_eq!(state.monitors().monitors[0].active_workspace_name, "2");
    }

    #[test]
    fn apply_focused_mon_switches_focus_and_workspace() {
        let mut state = State::new();
        state.ingest_monitors(&sample_monitors());
        state.ingest_workspaces(&sample_workspaces());

        assert!(state.apply_focused_mon("HDMI-A-1", "2"));
        assert!(!state.apply_focused_mon("HDMI-A-1", "2"));

        let monitors = state.monitors().monitors;
        assert!(!monitors[0].focused);
        assert!(monitors[1].focused);
        assert_eq!(monitors[1].active_workspace_id, 2);
        assert_eq!(
            state.active_workspace(),
            HyprlandActiveWorkspace {
                id: 2,
                name: "2".to_owned(),
                monitor: "HDMI-A-1".to_owned(),
            }
        );
    }

    #[test]
    fn apply_active_window_updates_and_skips_duplicate() {
        let mut state = State::new();
        assert!(state.apply_active_window("kitty", "nvim"));
        assert!(!state.apply_active_window("kitty", "nvim"));

        assert_eq!(
            state.active_window(),
            HyprlandActiveWindow {
                class: "kitty".to_owned(),
                title: "nvim".to_owned(),
            }
        );
    }

    #[test]
    fn address_normalization_and_order_preserving_open_close() {
        let mut state = State::new();
        state.ingest_workspaces(&sample_workspaces());
        state.ingest_clients(&sample_clients());

        // Event socket sends address without 0x; stored with 0x.
        assert!(state.apply_open_window("ddd", "1", "foot", "term"));
        // Duplicate open with 0x is ignored.
        assert!(!state.apply_open_window("0xddd", "1", "foot", "term"));
        assert_eq!(state.clients().clients[2].address, "0xddd");
        assert_eq!(state.workspaces().workspaces[0].windows, 3);

        // Close hydrated client (ingested with 0xaaa) using event address without 0x.
        assert!(state.apply_close_window("aaa"));
        assert_eq!(state.workspaces().workspaces[0].windows, 2);

        // Remaining clients preserve original order (0xbbb then 0xddd).
        let addresses: Vec<String> = state
            .clients()
            .clients
            .into_iter()
            .map(|c| c.address)
            .collect();
        assert_eq!(addresses, vec!["0xbbb", "0xddd"]);

        // Closing unknown window returns false.
        assert!(!state.apply_close_window("deadbeef"));
    }

    #[test]
    fn apply_create_and_destroy_workspace_preserves_order() {
        let mut state = State::new();
        assert!(state.apply_create_workspace("1"));
        assert!(state.apply_create_workspace("2"));
        assert!(state.apply_create_workspace("3"));
        assert!(!state.apply_create_workspace("2"));

        assert!(state.apply_destroy_workspace("1"));
        assert!(!state.apply_destroy_workspace("99"));

        let names: Vec<String> = state
            .workspaces()
            .workspaces
            .into_iter()
            .map(|w| w.name)
            .collect();
        assert_eq!(names, vec!["2", "3"]);
    }

    #[test]
    fn apply_monitor_added_and_removed_preserves_order() {
        let mut state = State::new();
        assert!(state.apply_monitor_added("DP-1"));
        assert!(state.apply_monitor_added("HDMI-A-1"));
        assert!(state.apply_monitor_added("eDP-1"));
        assert!(!state.apply_monitor_added("DP-1"));

        assert!(state.apply_monitor_removed("DP-1"));
        assert!(!state.apply_monitor_removed("VGA-1"));

        let names: Vec<String> = state
            .monitors()
            .monitors
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(names, vec!["HDMI-A-1", "eDP-1"]);
    }

    #[test]
    fn apply_dispatches_and_unknown_event_is_noop() {
        let mut state = State::new();
        assert!(!state.apply(&Event::Unknown));
        assert!(state.apply(&Event::CreateWorkspace {
            name: "1".to_owned(),
        }));
        assert!(state.apply(&Event::MonitorAdded {
            name: "DP-1".to_owned(),
        }));
        assert!(state.apply(&Event::FocusedMon {
            monitor: "DP-1".to_owned(),
            workspace: "1".to_owned(),
        }));
        assert!(state.apply(&Event::ActiveWindow {
            class: "kitty".to_owned(),
            title: "sh".to_owned(),
        }));
        assert!(state.apply(&Event::OpenWindow {
            address: "123".to_owned(),
            workspace: "1".to_owned(),
            class: "kitty".to_owned(),
            title: "sh".to_owned(),
        }));
        assert!(state.apply(&Event::CloseWindow {
            address: "0x123".to_owned(),
        }));
        assert!(state.apply(&Event::Workspace {
            name: "2".to_owned(),
        }));
        assert!(state.apply(&Event::DestroyWorkspace {
            name: "1".to_owned(),
        }));
        assert!(state.apply(&Event::MonitorRemoved {
            name: "DP-1".to_owned(),
        }));
    }

    fn workspace_windows(state: &State, name: &str) -> u32 {
        state
            .workspaces()
            .workspaces
            .iter()
            .find(|ws| ws.name == name)
            .map_or(0, |ws| ws.windows)
    }

    #[test]
    fn moving_a_window_updates_its_workspace_and_both_counts() {
        let mut state = State::new();
        state.ingest_workspaces(&sample_workspaces());
        state.ingest_clients(&sample_clients());

        assert!(state.apply(&Event::MoveWindow {
            address: "aaa".to_owned(),
            workspace: "2".to_owned(),
        }));
        assert_eq!(workspace_windows(&state, "1"), 1);
        assert_eq!(workspace_windows(&state, "2"), 2);
        let client = &state.clients().clients[0];
        assert_eq!(
            (client.workspace_id, client.workspace_name.as_str()),
            (2, "2")
        );

        state.apply(&Event::CloseWindow {
            address: "0xaaa".to_owned(),
        });
        assert_eq!(workspace_windows(&state, "1"), 1);
        assert_eq!(workspace_windows(&state, "2"), 1);
    }

    #[test]
    fn v2_events_give_created_workspaces_and_monitors_their_ids() {
        let mut state = State::new();
        state.ingest_monitors(&sample_monitors());
        state.apply(&Event::CreateWorkspace {
            name: "3".to_owned(),
        });
        state.apply(&Event::CreateWorkspaceV2 {
            id: 3,
            name: "3".to_owned(),
        });
        state.apply(&Event::Workspace {
            name: "3".to_owned(),
        });
        assert_eq!(state.active_workspace().id, 3);
        assert_eq!(state.monitors().monitors[0].active_workspace_id, 3);

        state.apply(&Event::MonitorAdded {
            name: "DP-2".to_owned(),
        });
        state.apply(&Event::MonitorAddedV2 {
            id: 2,
            name: "DP-2".to_owned(),
        });
        assert_eq!(state.monitors().monitors[2].id, 2);
    }

    #[test]
    fn workspace_hydration_repairs_monitor_ids_and_focus_keeps_them() {
        let mut state = State::new();
        state.ingest_monitors(&sample_monitors());
        assert!(state.apply(&Event::FocusedMon {
            monitor: "HDMI-A-1".to_owned(),
            workspace: "2".to_owned(),
        }));
        // No workspaces hydrated yet: the monitor keeps the id it was hydrated with.
        assert_eq!(state.monitors().monitors[1].active_workspace_id, 2);

        state.apply(&Event::Workspace {
            name: "1".to_owned(),
        });
        assert_eq!(state.monitors().monitors[1].active_workspace_id, 0);
        state.ingest_workspaces(&sample_workspaces());
        assert_eq!(state.monitors().monitors[1].active_workspace_id, 1);
    }

    #[test]
    fn losing_all_monitors_clears_the_active_workspace() {
        let mut state = State::new();
        state.ingest_monitors(&sample_monitors());
        state.ingest_workspaces(&sample_workspaces());
        assert!(state.ingest_monitors(&[]));
        assert_eq!(state.active_workspace().name, "");
        assert!(state.workspaces().workspaces.iter().all(|ws| !ws.active));
    }
}
