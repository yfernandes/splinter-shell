//! What the audio commands send to PipeWire: channel volumes, `Props` and `Route` params, and the
//! metadata that picks a default. Pure; [`pipewire`](super::pipewire) owns the objects they go to.

use std::io::Cursor;

use pipewire::spa;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::serialize::PodSerializer;
use pipewire::spa::pod::{Object, Property, Value, ValueArray};

use super::reducer::AudioKind;

pub(super) const SET_VOLUME: &str = "audio.set_volume";
pub(super) const SET_MUTE: &str = "audio.set_mute";
pub(super) const SET_DEFAULT: &str = "audio.set_default";

/// How loud a node's channels are next to each other, with the loudest at 1.
///
/// Kept apart from the volume because at volume 0 the channels no longer tell.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Balance(Vec<f32>);

impl Balance {
    /// Takes over the balance of `volumes`. Silence keeps the last one.
    pub(super) fn follow(&mut self, volumes: &[f32]) {
        let loudest = volumes.iter().copied().fold(0.0, f32::max);
        if loudest > 0.0 && volumes.iter().all(|volume| volume.is_finite()) {
            self.0 = volumes.iter().map(|volume| volume / loudest).collect();
        } else if self.0.len() != volumes.len() {
            self.0 = vec![1.0; volumes.len()];
        }
    }

    /// The channel volumes that put the loudest channel at `linear`. `None` while the node hasn't
    /// said which channels it has.
    pub(super) fn at(&self, linear: f32) -> Option<Vec<f32>> {
        (!self.0.is_empty()).then(|| self.0.iter().map(|share| share * linear).collect())
    }
}

/// The active route of a device for one of its nodes: the port, such as speakers or headphones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Route {
    /// Which port.
    pub(super) index: i32,
    /// Which node, as in the node's `card.profile.device`.
    pub(super) device: i32,
}

/// Decodes a `Route` param of a device.
pub(super) fn decode_route(pod: &[u8]) -> Option<Route> {
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(pod) else {
        return None;
    };
    let int = |key| {
        let property = object.properties.iter().find(|prop| prop.key == key)?;
        match property.value {
            Value::Int(value) => Some(value),
            _ => None,
        }
    };
    Some(Route {
        index: int(spa::sys::SPA_PARAM_ROUTE_index)?,
        device: int(spa::sys::SPA_PARAM_ROUTE_device)?,
    })
}

pub(super) fn volume_property(channels: Vec<f32>) -> Property {
    Property::new(
        spa::sys::SPA_PROP_channelVolumes,
        Value::ValueArray(ValueArray::Float(channels)),
    )
}

pub(super) fn mute_property(muted: bool) -> Property {
    Property::new(spa::sys::SPA_PROP_mute, Value::Bool(muted))
}

/// A `Props` param with one property. What it leaves out stays as it is.
pub(super) fn props_pod(property: Property) -> Option<Vec<u8>> {
    serialize(&props(property))
}

/// The same for a route. `save` makes the session manager remember it, as other mixers do.
pub(super) fn route_pod(route: Route, property: Property) -> Option<Vec<u8>> {
    serialize(&Value::Object(Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamRoute,
        id: spa::sys::SPA_PARAM_Route,
        properties: vec![
            Property::new(spa::sys::SPA_PARAM_ROUTE_index, Value::Int(route.index)),
            Property::new(spa::sys::SPA_PARAM_ROUTE_device, Value::Int(route.device)),
            Property::new(spa::sys::SPA_PARAM_ROUTE_props, props(property)),
            Property::new(spa::sys::SPA_PARAM_ROUTE_save, Value::Bool(true)),
        ],
    }))
}

fn props(property: Property) -> Value {
    Value::Object(Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Props,
        id: spa::sys::SPA_PARAM_Props,
        properties: vec![property],
    })
}

fn serialize(value: &Value) -> Option<Vec<u8>> {
    let (pod, _) = PodSerializer::serialize(Cursor::new(Vec::new()), value).ok()?;
    Some(pod.into_inner())
}

/// The `kind` argument of `audio.set_default`.
pub(super) fn default_kind(kind: &str) -> Option<AudioKind> {
    match kind {
        "sink" => Some(AudioKind::Sink),
        "source" => Some(AudioKind::Source),
        _ => None,
    }
}

/// The metadata key and value that ask for `name` as the default.
///
/// The `configured` key is the user's choice. The session manager stores it and derives
/// `default.audio.*`, the default in use, from it.
pub(super) fn default_property(kind: AudioKind, name: &str) -> Option<(&'static str, String)> {
    let key = match kind {
        AudioKind::Sink => "default.configured.audio.sink",
        AudioKind::Source => "default.configured.audio.source",
        AudioKind::Stream => return None,
    };
    Some((key, serde_json::json!({ "name": name }).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balance(volumes: &[f32]) -> Balance {
        let mut balance = Balance::default();
        balance.follow(volumes);
        balance
    }

    #[test]
    fn volume_keeps_the_balance() {
        let left = balance(&[0.5, 0.125]);
        assert_eq!(left.at(1.0), Some(vec![1.0, 0.25]));
        assert_eq!(left.at(0.2), Some(vec![0.2, 0.05]));
        assert_eq!(balance(&[0.3, 0.3]).at(0.7), Some(vec![0.7, 0.7]));
        assert_eq!(balance(&[0.0, 0.4]).at(0.1), Some(vec![0.0, 0.1]));
    }

    #[test]
    fn balance_survives_silence() {
        let mut left = balance(&[0.5, 0.125]);
        left.follow(&[0.0, 0.0]);
        assert_eq!(left.at(1.0), Some(vec![1.0, 0.25]));

        // Other channels than before, so the old balance says nothing about them.
        left.follow(&[0.0; 3]);
        assert_eq!(left.at(0.5), Some(vec![0.5; 3]));
    }

    #[test]
    fn unknown_balance_is_even() {
        assert_eq!(balance(&[0.0, 0.0]).at(0.5), Some(vec![0.5, 0.5]));
        assert_eq!(balance(&[f32::INFINITY, 1.0]).at(0.5), Some(vec![0.5, 0.5]));
        assert_eq!(balance(&[f32::NAN, 1.0]).at(0.5), Some(vec![0.5, 0.5]));
        assert_eq!(balance(&[]).at(0.5), None);
        assert_eq!(Balance::default().at(0.5), None);
    }

    #[test]
    fn route_param_names_the_port_and_saves() {
        let route = Route {
            index: 2,
            device: 3,
        };
        let pod = route_pod(route, volume_property(vec![0.5, 0.25])).expect("a pod");
        assert_eq!(decode_route(&pod), Some(route));

        let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(&pod) else {
            panic!("not an object");
        };
        let value = |key| {
            let property = object.properties.iter().find(|prop| prop.key == key);
            property.map(|prop| prop.value.clone())
        };
        assert_eq!(object.id, spa::sys::SPA_PARAM_Route);
        assert_eq!(
            value(spa::sys::SPA_PARAM_ROUTE_save),
            Some(Value::Bool(true))
        );
        assert_eq!(
            value(spa::sys::SPA_PARAM_ROUTE_props),
            Some(props(volume_property(vec![0.5, 0.25])))
        );
    }

    #[test]
    fn other_or_broken_params_are_no_route() {
        let props = props_pod(mute_property(true)).expect("a pod");
        assert_eq!(decode_route(&props), None);
        assert_eq!(decode_route(&props[..10]), None);
        assert_eq!(decode_route(&[]), None);
    }

    #[test]
    fn default_is_configured_by_name() {
        assert_eq!(default_kind("sink"), Some(AudioKind::Sink));
        assert_eq!(default_kind("source"), Some(AudioKind::Source));
        assert_eq!(default_kind("Sink"), None);
        assert_eq!(
            default_property(AudioKind::Sink, "alsa_output.pci"),
            Some((
                "default.configured.audio.sink",
                String::from(r#"{"name":"alsa_output.pci"}"#)
            ))
        );
        assert_eq!(
            default_property(AudioKind::Source, r#"in "1""#),
            Some((
                "default.configured.audio.source",
                String::from(r#"{"name":"in \"1\""}"#)
            ))
        );
    }
}
