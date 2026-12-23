//! Which configured surfaces exist and on which outputs (`docs/config.md` → `[surfaces.*]`).
//!
//! Pure: the [`App`](crate::App) feeds it the outputs it knows and the instances it has, and
//! creates what [`placements`] returns. Hotplug is the same call with a new list of outputs.

use crate::surface::SurfaceSpec;

/// One `[surfaces.<name>]` table, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceConfig {
    /// Where and how each instance sits. `spec.name` is the table key.
    pub spec: SurfaceSpec,
    /// `false` never creates it.
    pub enabled: bool,
    /// Creation order, lowest first; ties go by name.
    pub order: i32,
    /// Connector names to show on. Empty means every output.
    pub monitors: Vec<String>,
    /// One instance in total instead of one per matching output.
    pub singleton: bool,
    /// `false` starts it hidden: it has no instance at all, so it costs no context, until
    /// `shell.surface.set_visible` creates one. Hiding later keeps the instance and its page.
    pub visible: bool,
}

/// The surfaces to manage, in creation order: enabled only, by `order`, then name.
pub fn creation_order(mut surfaces: Vec<SurfaceConfig>) -> Vec<SurfaceConfig> {
    surfaces.retain(|surface| surface.enabled);
    surfaces.sort_by(|a, b| (a.order, &a.spec.name).cmp(&(b.order, &b.spec.name)));
    surfaces
}

/// An output as far as placement cares. `connector` is `None` until the compositor has named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSlot<K> {
    pub key: K,
    pub connector: Option<String>,
}

/// The instances to create now: `(index into surfaces, output key)`, in creation order.
///
/// - `surfaces` is in creation order (see [`creation_order`]); disabled and hidden ones get none.
/// - `outputs` are the outputs present. Unnamed ones get nothing yet: `start` needs the
///   connector, and `monitors` can't match without it.
/// - `placed` are the `(surface name, output key)` instances that exist, or that must not come
///   back on that output (closed by the shell or the compositor).
///
/// A singleton goes on the first present output in its `monitors` order, or by connector name
/// when `monitors` is empty, and only when it has no instance anywhere.
pub fn placements<K: Clone + PartialEq>(
    surfaces: &[SurfaceConfig],
    outputs: &[OutputSlot<K>],
    placed: &[(&str, &K)],
) -> Vec<(usize, K)> {
    let mut named: Vec<(&str, &K)> = outputs
        .iter()
        .filter_map(|output| Some((output.connector.as_deref()?, &output.key)))
        .collect();
    named.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = Vec::new();
    for (index, surface) in surfaces.iter().enumerate() {
        if !surface.enabled || !surface.visible {
            continue;
        }
        let name = surface.spec.name.as_str();
        let exists = |key: &K| placed.iter().any(|(n, k)| *n == name && *k == key);
        let matching: Vec<&K> = if surface.monitors.is_empty() {
            named.iter().map(|(_, key)| *key).collect()
        } else {
            surface
                .monitors
                .iter()
                .filter_map(|wanted| named.iter().find(|(c, _)| c == wanted))
                .map(|(_, key)| *key)
                .collect()
        };
        if surface.singleton {
            if placed.iter().any(|(n, _)| *n == name) {
                continue;
            }
            if let Some(key) = matching.first() {
                out.push((index, (*key).clone()));
            }
        } else {
            out.extend(
                matching
                    .into_iter()
                    .filter(|key| !exists(key))
                    .map(|key| (index, key.clone())),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::InputRegion;
    use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

    fn surface(name: &str) -> SurfaceConfig {
        SurfaceConfig {
            spec: SurfaceSpec {
                name: name.into(),
                namespace: "test".into(),
                layer: Layer::Top,
                anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                width: 0,
                height: 30,
                exclusive_zone: 30,
                keyboard: KeyboardInteractivity::None,
                input: InputRegion::Full,
            },
            enabled: true,
            order: 0,
            monitors: vec![],
            singleton: false,
            visible: true,
        }
    }

    fn outputs(names: &[&str]) -> Vec<OutputSlot<u32>> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| OutputSlot {
                key: i as u32,
                connector: Some((*name).into()),
            })
            .collect()
    }

    fn names(surfaces: &[SurfaceConfig]) -> Vec<&str> {
        surfaces.iter().map(|s| s.spec.name.as_str()).collect()
    }

    #[test]
    fn creation_order_drops_disabled_and_sorts_by_order_then_name() {
        let mut off = surface("aaa");
        off.enabled = false;
        let mut late = surface("early-name");
        late.order = 5;
        let mut first = surface("zzz");
        first.order = -1;
        let sorted = creation_order(vec![surface("bar"), off, late, surface("border"), first]);
        assert_eq!(names(&sorted), ["zzz", "bar", "border", "early-name"]);
    }

    #[test]
    fn one_instance_per_output_by_default() {
        let surfaces = vec![surface("bar"), surface("border")];
        let got = placements(&surfaces, &outputs(&["DP-1", "HDMI-A-1"]), &[]);
        assert_eq!(got, [(0, 0), (0, 1), (1, 0), (1, 1)]);
    }

    #[test]
    fn monitors_filter_outputs() {
        let mut bar = surface("bar");
        bar.monitors = vec!["HDMI-A-1".into(), "missing".into()];
        let got = placements(&[bar], &outputs(&["DP-1", "HDMI-A-1"]), &[]);
        assert_eq!(got, [(0, 1)]);
    }

    #[test]
    fn existing_instances_are_not_recreated() {
        let surfaces = vec![surface("bar")];
        let got = placements(&surfaces, &outputs(&["DP-1", "DP-2"]), &[("bar", &0)]);
        assert_eq!(got, [(0, 1)]);
    }

    #[test]
    fn singleton_takes_one_output_in_preference_order() {
        let mut osd = surface("osd");
        osd.singleton = true;
        let outs = outputs(&["HDMI-A-1", "DP-1"]);
        assert_eq!(placements(&[osd.clone()], &outs, &[]), [(0, 1)]);
        osd.monitors = vec!["HDMI-A-1".into(), "DP-1".into()];
        assert_eq!(placements(&[osd.clone()], &outs, &[]), [(0, 0)]);
        assert!(placements(&[osd], &outs, &[("osd", &1)]).is_empty());
    }

    #[test]
    fn singleton_moves_when_its_output_goes() {
        let mut osd = surface("osd");
        osd.singleton = true;
        // DP-1 (key 1) was unplugged: its instance is gone from `placed`.
        let remaining = vec![OutputSlot {
            key: 0,
            connector: Some("HDMI-A-1".into()),
        }];
        assert_eq!(placements(&[osd], &remaining, &[]), [(0, 0)]);
    }

    #[test]
    fn unnamed_outputs_wait() {
        let outs = vec![OutputSlot {
            key: 7u32,
            connector: None,
        }];
        assert!(placements(&[surface("bar")], &outs, &[]).is_empty());
    }

    #[test]
    fn hidden_and_disabled_surfaces_get_no_instance() {
        let mut hidden = surface("launcher");
        hidden.visible = false;
        let mut off = surface("off");
        off.enabled = false;
        assert!(placements(&[hidden, off], &outputs(&["DP-1"]), &[]).is_empty());
    }

    #[test]
    fn replug_recreates() {
        let surfaces = vec![surface("bar")];
        // After unplug there is nothing left on key 1; once it is back it gets an instance.
        let got = placements(&surfaces, &outputs(&["DP-1", "DP-2"]), &[("bar", &0)]);
        assert_eq!(got, [(0, 1)]);
    }
}
