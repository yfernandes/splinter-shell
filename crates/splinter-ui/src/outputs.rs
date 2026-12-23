//! The `shell.monitors` payload: the connected outputs, from what SCTK knows about them.
//! Spec: `docs/services.md` → outputs.

use serde_json::Value;
use smithay_client_toolkit::output::OutputInfo;
use splinter_ipc::schema::shell::{MonitorInfo, MonitorList};

/// What the payload needs from one output. SCTK fills it from several events (`wl_output`, then
/// `xdg_output` for the name and the logical geometry), so every part may still be missing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutputRecord {
    /// The `wl_output` global name.
    pub id: u32,
    /// `None` until `xdg_output` (or `wl_output` v4) names it.
    pub connector: Option<String>,
    /// Position in compositor space, from `xdg_output`.
    pub logical_position: Option<(i32, i32)>,
    /// Size in compositor space, from `xdg_output`.
    pub logical_size: Option<(i32, i32)>,
    /// Position from `wl_output.geometry`, the fallback.
    pub location: (i32, i32),
    /// The current mode in physical pixels, the fallback for the size.
    pub mode_size: Option<(i32, i32)>,
    /// The integer `wl_output.scale`.
    pub scale_factor: i32,
    /// The true scale, when a surface on the output was given one by `wp_fractional_scale_v1`.
    pub fractional_scale: Option<f64>,
}

impl From<&OutputInfo> for OutputRecord {
    fn from(info: &OutputInfo) -> Self {
        Self {
            id: info.id,
            connector: info.name.clone(),
            logical_position: info.logical_position,
            logical_size: info.logical_size,
            location: info.location,
            mode_size: info
                .modes
                .iter()
                .find(|mode| mode.current)
                .map(|mode| mode.dimensions),
            scale_factor: info.scale_factor,
            fractional_scale: None,
        }
    }
}

/// The monitor list for `records`, ordered by id. An output without a connector name is left
/// out until it has one: the schema requires it, and the update that names it republishes.
pub(crate) fn monitor_list(records: &[OutputRecord]) -> MonitorList {
    let mut monitors: Vec<MonitorInfo> = records.iter().filter_map(monitor).collect();
    monitors.sort_by_key(|monitor| monitor.id);
    MonitorList { monitors }
}

/// The `shell.monitors` payload for `list`.
pub(crate) fn monitors_payload(list: &MonitorList) -> Value {
    serde_json::to_value(list).expect("a monitor list is plain data")
}

fn monitor(record: &OutputRecord) -> Option<MonitorInfo> {
    let connector = record.connector.clone().filter(|name| !name.is_empty())?;
    let scale = record.scale_factor.max(1);
    let (x, y) = record.logical_position.unwrap_or(record.location);
    // Without xdg_output the logical size is the mode divided by the scale.
    let (width, height) = record.logical_size.unwrap_or_else(|| {
        let (w, h) = record.mode_size.unwrap_or((0, 0));
        (w / scale, h / scale)
    });
    Some(MonitorInfo {
        id: record.id,
        connector,
        x,
        y,
        width: width.max(0) as u32,
        height: height.max(0) as u32,
        scale: record
            .fractional_scale
            .filter(|scale| *scale > 0.0)
            .unwrap_or(f64::from(scale)),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn record(id: u32, connector: Option<&str>) -> OutputRecord {
        OutputRecord {
            id,
            connector: connector.map(str::to_owned),
            logical_position: Some((1920, 0)),
            logical_size: Some((2560, 1440)),
            location: (9, 9),
            mode_size: Some((2560, 1440)),
            scale_factor: 1,
            fractional_scale: None,
        }
    }

    #[test]
    fn payload_has_the_reference_fields() {
        let payload = monitors_payload(&monitor_list(&[record(7, Some("DP-1"))]));
        assert_eq!(
            payload,
            json!({ "monitors": [{
                "id": 7, "connector": "DP-1", "x": 1920, "y": 0,
                "width": 2560, "height": 1440, "scale": 1.0
            }]})
        );
    }

    #[test]
    fn payload_passes_the_schema() {
        let payload = monitors_payload(&monitor_list(&[
            record(1, Some("DP-1")),
            record(2, Some("eDP-1")),
        ]));
        splinter_ipc::schema::validate_event("shell.monitors", &payload).unwrap();
    }

    #[test]
    fn no_outputs_is_an_empty_list() {
        assert_eq!(
            monitors_payload(&monitor_list(&[])),
            json!({ "monitors": [] })
        );
    }

    #[test]
    fn unnamed_outputs_wait_for_their_name() {
        let list = monitor_list(&[record(1, None), record(2, Some("")), record(3, Some("A"))]);
        let ids: Vec<u32> = list.monitors.iter().map(|m| m.id).collect();
        assert_eq!(ids, [3]);
    }

    #[test]
    fn ordered_by_id() {
        let list = monitor_list(&[record(9, Some("B")), record(2, Some("A"))]);
        let ids: Vec<u32> = list.monitors.iter().map(|m| m.id).collect();
        assert_eq!(ids, [2, 9]);
    }

    #[test]
    fn falls_back_to_the_mode_and_wl_output_location() {
        let mut r = record(1, Some("DP-1"));
        r.logical_position = None;
        r.logical_size = None;
        r.scale_factor = 2;
        r.mode_size = Some((3840, 2160));
        let m = &monitor_list(&[r]).monitors[0];
        assert_eq!((m.x, m.y, m.width, m.height), (9, 9, 1920, 1080));
        assert_eq!(m.scale, 2.0);
    }

    #[test]
    fn a_known_fractional_scale_wins_over_the_integer_one() {
        let mut r = record(1, Some("DP-1"));
        r.scale_factor = 2;
        r.fractional_scale = Some(1.5);
        assert_eq!(monitor_list(&[r.clone()]).monitors[0].scale, 1.5);
        r.fractional_scale = None;
        assert_eq!(monitor_list(&[r]).monitors[0].scale, 2.0);
    }

    #[test]
    fn missing_geometry_is_zero_sized() {
        let mut r = record(1, Some("DP-1"));
        r.logical_size = None;
        r.mode_size = None;
        r.scale_factor = 0;
        let m = &monitor_list(&[r]).monitors[0];
        assert_eq!((m.width, m.height, m.scale), (0, 0, 1.0));
    }
}
