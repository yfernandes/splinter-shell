// Mock fixture data for IPC mock mode. Each key is an event channel; values
// are typed by the same generated schema as the real payloads, so fixtures
// can't drift from the wire format.
//
// Add/update entries here as new channels are defined in crates/splinter-ipc.

import type { EventPayloads } from '../ipc-types.ts';

export const fixtures: Partial<EventPayloads> = {
  'hyprland.workspaces': {
    workspaces: [
      { id: 1, name: '1', monitor: 'DP-1', windows: 2, active: true },
      { id: 2, name: '2', monitor: 'DP-1', windows: 0, active: false },
      { id: 3, name: '3', monitor: 'DP-1', windows: 5, active: false },
      { id: 4, name: '4', monitor: 'DP-1', windows: 1, active: false },
      { id: 5, name: '5', monitor: 'HDMI-A-1', windows: 3, active: true },
      { id: 6, name: '6', monitor: 'HDMI-A-1', windows: 0, active: false },
    ],
  },
  'hyprland.active_workspace': { id: 1, name: '1', monitor: 'DP-1' },
  'hyprland.clients': {
    clients: [
      {
        address: '0x001',
        class: 'Ghostty',
        title: 'cargo test',
        workspace_id: 1,
        workspace_name: '1',
      },
      {
        address: '0x002',
        class: 'Firefox',
        title: 'Splinter renderer reference',
        workspace_id: 1,
        workspace_name: '1',
      },
      {
        address: '0x003',
        class: 'Code',
        title: 'splinter',
        workspace_id: 3,
        workspace_name: '3',
      },
    ],
  },
  'hyprland.monitors': {
    monitors: [
      { id: 0, name: 'DP-1', active_workspace_id: 1, active_workspace_name: '1', focused: true },
      { id: 1, name: 'HDMI-A-1', active_workspace_id: 5, active_workspace_name: '5', focused: false },
    ],
  },
  'hyprland.active_window': {
    class: 'Ghostty',
    title: 'splinter reference bundle',
  },
  'audio.sink.default': {
    volume: 52,
    muted: false,
  },
  'shell.monitors': {
    monitors: [
      { id: 0, connector: 'DP-1', x: 0, y: 0, width: 2560, height: 1440, scale: 1.25 },
      { id: 1, connector: 'HDMI-A-1', x: 2560, y: 0, width: 1920, height: 1080, scale: 1 },
    ],
  },
  'brightness.screen': {
    value: 0.72,
    raw: 720,
    max: 1000,
    device: 'intel_backlight',
  },
  'brightness.keyboard': {
    value: 0.33,
    raw: 1,
    max: 3,
    device: 'kbd_backlight',
  },
  'system.cpu': {
    percent: 37.5,
  },
  'system.memory': {
    total_kb: 32768000,
    available_kb: 19398656,
    used_kb: 13369344,
    percent: 40.8,
  },
  'system.disk': {
    mountpoint: '/',
    total_bytes: 1_000_000_000_000,
    free_bytes: 612_000_000_000,
    used_bytes: 388_000_000_000,
    percent: 38.8,
  },
  'power.battery': {
    present: true,
    state: 'discharging',
    percent: 0.64,
    time_to: 13_200,
    rate_w: 8.4,
    on_battery: true,
  },
  'power.profile': {
    active: 'balanced',
    profiles: [
      { profile: 'power-saver', driver: 'power-profiles-daemon' },
      { profile: 'balanced', driver: 'power-profiles-daemon' },
      { profile: 'performance', driver: 'power-profiles-daemon' },
    ],
  },
  'network.devices': {
    devices: [
      {
        path: '/org/freedesktop/NetworkManager/Devices/2',
        kind: 'wifi',
        interface: 'wlan0',
        state: 100,
      },
      {
        path: '/org/freedesktop/NetworkManager/Devices/3',
        kind: 'ethernet',
        interface: 'enp5s0',
        state: 30,
      },
    ],
  },
  'network.wifi.aps': {
    access_points: [
      {
        path: '/org/freedesktop/NetworkManager/AccessPoint/10',
        device: '/org/freedesktop/NetworkManager/Devices/2',
        ssid: 'lab-net',
        strength: 86,
        security: 'wpa',
        bssid: 'AA:BB:CC:DD:EE:10',
        active: true,
      },
      {
        path: '/org/freedesktop/NetworkManager/AccessPoint/11',
        device: '/org/freedesktop/NetworkManager/Devices/2',
        ssid: 'guest',
        strength: 48,
        security: 'open',
        bssid: 'AA:BB:CC:DD:EE:11',
        active: false,
      },
    ],
  },
  'network.state': {
    available: true,
    state: 70,
    connectivity: 4,
  },
  'bt.adapters': {
    adapters: [
      {
        path: '/org/bluez/hci0',
        address: '00:11:22:33:44:55',
        alias: 'workstation',
        powered: true,
        discovering: false,
        discoverable: false,
      },
    ],
  },
  'bt.devices': {
    devices: [
      {
        path: '/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF',
        adapter: '/org/bluez/hci0',
        address: 'AA:BB:CC:DD:EE:FF',
        alias: 'Headphones',
        icon: 'audio-headphones',
        connected: true,
        paired: true,
        battery: 0.78,
      },
      {
        path: '/org/bluez/hci0/dev_10_20_30_40_50_60',
        adapter: '/org/bluez/hci0',
        address: '10:20:30:40:50:60',
        alias: 'Keyboard',
        icon: 'input-keyboard',
        connected: false,
        paired: true,
        battery: 0.54,
      },
    ],
  },
  'notifications.posted': {
    id: 42,
    app_name: 'Calendar',
    app_icon: 'x-office-calendar',
    summary: 'Standup in 10 minutes',
    body: 'Project sync in the main room.',
    actions: [
      { key: 'default', label: 'Open' },
      { key: 'dismiss', label: 'Dismiss' },
    ],
    image: null,
    expire_timeout_ms: 5000,
  },
  'notifications.closed': {
    id: 41,
    reason: 'expired',
  },
  'notifications.dnd': { enabled: false },
  'session.sleep': { sleeping: false, sleeps: 0 },
  'tray.items': {
    items: [
      {
        id: 'nm-applet',
        bus_name: ':1.104',
        object_path: '/StatusNotifierItem',
        title: 'Network',
        status: 'Active',
        icon: { kind: 'named_icon', value: 'network-wireless-signal-excellent-symbolic' },
        tooltip: 'Connected to lab-net',
      },
      {
        id: 'blueman',
        bus_name: ':1.105',
        object_path: '/StatusNotifierItem',
        title: 'Bluetooth',
        status: 'Active',
        icon: { kind: 'named_icon', value: 'bluetooth-active-symbolic' },
        tooltip: 'Headphones connected',
      },
    ],
  },
  'tray.menu': {
    id: 'nm-applet',
    items: [
      { id: 1, parent_id: null, label: 'Enable Wi-Fi', enabled: true, visible: true },
      { id: 2, parent_id: null, label: 'lab-net', enabled: false, visible: true },
      { id: 3, parent_id: null, label: 'Network Settings', enabled: true, visible: true },
    ],
  },
  'audio.sinks': {
    nodes: [
      { id: 51, name: 'alsa_output.pci.analog-stereo', nick: 'Speakers', volume: 0.52, muted: false },
      { id: 62, name: 'bluez_output.headphones.a2dp-sink', nick: 'Headphones', volume: 0.68, muted: false },
    ],
  },
  'audio.sources': {
    nodes: [
      { id: 72, name: 'alsa_input.pci.analog-stereo', nick: 'Mic', volume: 0.44, muted: true },
    ],
  },
  'audio.default': {
    sink: 'bluez_output.headphones.a2dp-sink',
    source: 'alsa_input.pci.analog-stereo',
  },
  'media.players': {
    players: [
      {
        bus_name: 'org.mpris.MediaPlayer2.spotify',
        playback_status: 'playing',
        metadata: {
          title: 'Reference Harness',
          artist: 'splinter',
          album: 'IPC Fixtures',
          art_url: null,
          length_us: 214_000_000,
        },
        position_us: 73_000_000,
      },
    ],
  },
  'media.active': {
    bus_name: 'org.mpris.MediaPlayer2.spotify',
  },
};
