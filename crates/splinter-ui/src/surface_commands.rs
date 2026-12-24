//! `shell.surface.*` commands: change a surface at runtime (`docs/architecture.md` → Surfaces).
//!
//! The broker handlers only parse and queue. [`App`](crate::App) applies the queue between bus
//! deliveries, since it owns the surfaces, and answers each command with `{ "ok": bool }`:
//! `false` when no surface matches. What is pure lives here: finding the target instances and
//! turning the UI's rects into an input region.
//!
//! `claim_edge` lives in [`struts`](crate::struts).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde::de::DeserializeOwned;
use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity;
use splinter_ipc::broker::{Broker, Outcome, RequestId};
use splinter_ipc::envelope::{ErrorCode, ErrorPayload};
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::shell::{
    KeyboardMode, Rect, SetExclusiveZoneArgs, SetInputRegionArgs, SetKeyboardModeArgs,
    SetVisibleArgs,
};

/// `(x, y, width, height)` in whole logical pixels, surface-local.
pub(crate) type InputRect = (i32, i32, i32, i32);

/// What a command changes on the surfaces it targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    ExclusiveZone(i32),
    /// Already converted by [`input_rects`]. Empty takes no pointer input anywhere.
    InputRegion(Vec<InputRect>),
    Keyboard(KeyboardInteractivity),
    Visible(bool),
}

/// A command waiting for the [`App`](crate::App).
#[derive(Debug)]
pub(crate) struct Queued {
    pub request: RequestId,
    pub name: String,
    pub monitor: Option<String>,
    pub change: Change,
}

pub(crate) type Queue = Rc<RefCell<VecDeque<Queued>>>;

/// Register the handlers for the commands this module owns. They queue onto `queue`.
pub(crate) fn register(broker: &mut Broker, queue: &Queue) -> Result<(), SchemaError> {
    handler::<SetExclusiveZoneArgs>(broker, queue, "shell.surface.set_exclusive_zone", |a| {
        (a.name, a.monitor, Change::ExclusiveZone(a.zone))
    })?;
    handler::<SetInputRegionArgs>(broker, queue, "shell.surface.set_input_region", |a| {
        let rects = input_rects(&a.rects);
        (a.name, a.monitor, Change::InputRegion(rects))
    })?;
    handler::<SetKeyboardModeArgs>(broker, queue, "shell.surface.set_keyboard_mode", |a| {
        (a.name, a.monitor, Change::Keyboard(keyboard(a.mode)))
    })?;
    handler::<SetVisibleArgs>(broker, queue, "shell.surface.set_visible", |a| {
        (a.name, a.monitor, Change::Visible(a.visible))
    })
}

fn handler<A: DeserializeOwned + 'static>(
    broker: &mut Broker,
    queue: &Queue,
    channel: &'static str,
    parse: fn(A) -> (String, Option<String>, Change),
) -> Result<(), SchemaError> {
    let queue = queue.clone();
    broker.register_command(
        channel,
        Box::new(
            move |request, payload| match serde_json::from_value::<A>(payload.clone()) {
                Ok(args) => {
                    let (name, monitor, change) = parse(args);
                    queue.borrow_mut().push_back(Queued {
                        request,
                        name,
                        monitor,
                        change,
                    });
                    Outcome::Pending
                }
                Err(err) => Outcome::Fail(ErrorPayload {
                    code: ErrorCode::InvalidPayload,
                    message: format!("invalid payload for command '{channel}': {err}"),
                }),
            },
        ),
    )
}

pub(crate) fn keyboard(mode: KeyboardMode) -> KeyboardInteractivity {
    match mode {
        KeyboardMode::None => KeyboardInteractivity::None,
        KeyboardMode::Exclusive => KeyboardInteractivity::Exclusive,
        KeyboardMode::OnDemand => KeyboardInteractivity::OnDemand,
    }
}

/// The instances a command applies to: indices into `instances`, given as `(surface name,
/// output connector)`. `monitor` narrows it to one connector; an instance whose output has no
/// name never matches a monitor.
pub(crate) fn targets<'a>(
    instances: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    name: &str,
    monitor: Option<&str>,
) -> Vec<usize> {
    instances
        .into_iter()
        .enumerate()
        .filter(|(_, (n, connector))| {
            *n == name && monitor.is_none_or(|wanted| *connector == Some(wanted))
        })
        .map(|(index, _)| index)
        .collect()
}

/// The UI's rects as an input region. They are in surface coordinates as painted, after CSS
/// transforms, which is what this host's `getBoundingClientRect()` returns. Empty ones go.
/// Clipping waits for [`clip_rects`], since the surface can be resized after the command.
pub(crate) fn input_rects(rects: &[Rect]) -> Vec<InputRect> {
    rects
        .iter()
        .filter(|r| r.w > 0 && r.h > 0)
        .map(|r| (r.x, r.y, r.w, r.h))
        .collect()
}

/// `rects` in whole pixels and clipped to the surface. A box moved off it clips to nothing.
pub(crate) fn clip_rects(
    rects: impl IntoIterator<Item = kurbo::Rect>,
    width: u32,
    height: u32,
) -> Vec<InputRect> {
    let surface = kurbo::Rect::new(0.0, 0.0, width.into(), height.into());
    rects
        .into_iter()
        .map(|rect| rect.expand().intersect(surface))
        .filter(|rect| rect.area() > 0.0)
        .map(|r| {
            let (w, h) = (r.width() as i32, r.height() as i32);
            (r.x0 as i32, r.y0 as i32, w, h)
        })
        .collect()
}

/// Whole-pixel rects, clipped to a `width` x `height` surface.
pub(crate) fn clip_input(rects: &[InputRect], width: u32, height: u32) -> Vec<InputRect> {
    let boxes = rects.iter().map(|&(x, y, w, h)| {
        kurbo::Rect::from_origin_size((f64::from(x), f64::from(y)), (f64::from(w), f64::from(h)))
    });
    clip_rects(boxes, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use splinter_ipc::Envelope;

    #[test]
    fn targets_match_by_name_then_by_monitor() {
        let instances = [
            ("bar", Some("DP-1")),
            ("bar", Some("HDMI-A-1")),
            ("osd", Some("DP-1")),
            ("bar", None),
        ];
        assert_eq!(targets(instances, "bar", None), [0, 1, 3]);
        assert_eq!(targets(instances, "bar", Some("HDMI-A-1")), [1]);
        assert_eq!(targets(instances, "osd", Some("DP-1")), [2]);
        assert!(targets(instances, "osd", Some("HDMI-A-1")).is_empty());
        assert!(targets(instances, "launcher", None).is_empty());
    }

    #[test]
    fn empty_rects_are_dropped() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let got = input_rects(&[rect(0, 0, 10, 10), rect(5, 5, 0, 4), rect(1, 1, 3, -2)]);
        assert_eq!(got, [(0, 0, 10, 10)]);
        assert!(input_rects(&[]).is_empty());
    }

    #[test]
    fn rects_are_clipped_to_the_surface() {
        let rects = [
            (-10, -10, 20, 20),
            (90, 20, 50, 5),
            (200, 0, 10, 10),
            (10, 10, 5, 5),
        ];
        assert_eq!(
            clip_input(&rects, 100, 30),
            [(0, 0, 10, 10), (90, 20, 10, 5), (10, 10, 5, 5)]
        );
    }

    #[test]
    fn transformed_boxes_cover_whole_pixels_and_stay_on_the_surface() {
        let rect = kurbo::Rect::new;
        let rects = [
            rect(1.5, 2.2, 10.1, 20.0),
            // Partly past the right edge, then fully off it.
            rect(60.0, 0.0, 128.0, 404.0),
            rect(68.0, 0.0, 136.0, 404.0),
            rect(5.0, 5.0, 5.0, 9.0),
        ];
        assert_eq!(
            clip_rects(rects, 68, 404),
            [(1, 2, 10, 18), (60, 0, 8, 404)]
        );
    }

    fn command(
        broker: &mut Broker,
        client: splinter_ipc::broker::ClientId,
        channel: &str,
        payload: serde_json::Value,
    ) {
        let text = json!({"v": 1, "type": "command", "id": channel, "channel": channel, "payload": payload});
        let envelope: Envelope = serde_json::from_value(text).unwrap();
        broker.handle(client, envelope).unwrap();
    }

    #[test]
    fn handlers_queue_parsed_commands() {
        let mut broker = Broker::new();
        let queue = Queue::default();
        register(&mut broker, &queue).unwrap();
        let client = broker.connect();
        command(
            &mut broker,
            client,
            "shell.surface.set_input_region",
            json!({"name": "bar", "rects": [{"x": 1, "y": 2, "w": 3, "h": 4}], "monitor": "DP-1"}),
        );
        command(
            &mut broker,
            client,
            "shell.surface.set_keyboard_mode",
            json!({"name": "bar", "mode": "on_demand"}),
        );
        let queued: Vec<_> = queue.borrow_mut().drain(..).collect();
        assert_eq!(queued[0].name, "bar");
        assert_eq!(queued[0].monitor.as_deref(), Some("DP-1"));
        assert_eq!(queued[0].change, Change::InputRegion(vec![(1, 2, 3, 4)]));
        assert_eq!(queued[1].monitor, None);
        assert_eq!(
            queued[1].change,
            Change::Keyboard(KeyboardInteractivity::OnDemand)
        );
    }

    #[test]
    fn a_bad_payload_is_refused_without_queueing() {
        let mut broker = Broker::new();
        let queue = Queue::default();
        register(&mut broker, &queue).unwrap();
        let client = broker.connect();
        command(
            &mut broker,
            client,
            "shell.surface.set_visible",
            json!({"name": "bar", "visible": "yes"}),
        );
        assert!(queue.borrow().is_empty());
        let reply = broker.drain_one().unwrap();
        assert_eq!(
            reply.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
    }
}
