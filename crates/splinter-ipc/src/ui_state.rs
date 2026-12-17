//! Shared shell-defined values under `ui.*`. Spec: `docs/architecture.md` → Surfaces.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::broker::{Broker, Outcome, RequestId};
use crate::envelope::{ErrorCode, ErrorPayload};
use crate::schema::SchemaError;
use crate::schema::shell::{UiSetArgs, UiToggleArgs};

/// Maximum byte length of a `ui.<key>` key segment.
pub const MAX_KEY_BYTES: usize = 64;

/// Maximum compact JSON byte length of a `ui.<key>` value.
pub const MAX_VALUE_BYTES: usize = 16 * 1024;

/// Maximum number of distinct keys stored in [`UiState`].
pub const MAX_KEYS: usize = 256;

#[derive(Debug)]
enum QueuedOp {
    Set(UiSetArgs),
    Toggle(UiToggleArgs),
}

#[derive(Debug)]
struct QueuedRequest {
    request_id: RequestId,
    op: QueuedOp,
}

/// In-memory store and command queue for shell-defined `ui.*` state.
#[derive(Debug)]
pub struct UiState {
    values: BTreeMap<String, Value>,
    queue: Rc<RefCell<VecDeque<QueuedRequest>>>,
}

impl UiState {
    /// Registers `ui.set` and `ui.toggle` handlers on `broker` and returns a new [`UiState`].
    pub fn register(broker: &mut Broker) -> Result<Self, SchemaError> {
        let queue = Rc::new(RefCell::new(VecDeque::new()));

        let set_queue = Rc::clone(&queue);
        broker.register_command(
            "ui.set",
            Box::new(move |request_id, payload| {
                match serde_json::from_value::<UiSetArgs>(payload.clone()) {
                    Ok(args) => {
                        set_queue.borrow_mut().push_back(QueuedRequest {
                            request_id,
                            op: QueuedOp::Set(args),
                        });
                        Outcome::Pending
                    }
                    Err(err) => Outcome::Fail(invalid_payload(format!(
                        "invalid payload for command 'ui.set': {err}"
                    ))),
                }
            }),
        )?;

        let toggle_queue = Rc::clone(&queue);
        broker.register_command(
            "ui.toggle",
            Box::new(move |request_id, payload| {
                match serde_json::from_value::<UiToggleArgs>(payload.clone()) {
                    Ok(args) => {
                        toggle_queue.borrow_mut().push_back(QueuedRequest {
                            request_id,
                            op: QueuedOp::Toggle(args),
                        });
                        Outcome::Pending
                    }
                    Err(err) => Outcome::Fail(invalid_payload(format!(
                        "invalid payload for command 'ui.toggle': {err}"
                    ))),
                }
            }),
        )?;

        Ok(Self {
            values: BTreeMap::new(),
            queue,
        })
    }

    /// Applies all queued `ui.set` and `ui.toggle` requests in FIFO order.
    pub fn run(&mut self, broker: &mut Broker) {
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some(req) = next else {
                break;
            };
            self.process_request(req, broker);
        }
    }

    fn process_request(&mut self, req: QueuedRequest, broker: &mut Broker) {
        match req.op {
            QueuedOp::Set(args) => match self.apply_set(args) {
                Ok(Some((key, value))) => {
                    if let Err(err) = broker.publish(&format!("ui.{key}"), value) {
                        let _ = broker.complete(req.request_id, Err(err.into_error_payload()));
                        return;
                    }
                    let _ = broker.complete(req.request_id, Ok(json!({ "ok": true })));
                }
                Ok(None) => {
                    let _ = broker.complete(req.request_id, Ok(json!({ "ok": true })));
                }
                Err(err) => {
                    let _ = broker.complete(req.request_id, Err(err));
                }
            },
            QueuedOp::Toggle(args) => match self.apply_toggle(&args.key) {
                Ok((key, value)) => {
                    if let Err(err) = broker.publish(&format!("ui.{key}"), Value::Bool(value)) {
                        let _ = broker.complete(req.request_id, Err(err.into_error_payload()));
                        return;
                    }
                    let _ = broker.complete(req.request_id, Ok(json!({ "value": value })));
                }
                Err(err) => {
                    let _ = broker.complete(req.request_id, Err(err));
                }
            },
        }
    }

    fn apply_set(&mut self, args: UiSetArgs) -> Result<Option<(String, Value)>, ErrorPayload> {
        validate_key(&args.key)?;
        validate_value_size(&args.value)?;

        if !self.values.contains_key(&args.key) && self.values.len() >= MAX_KEYS {
            return Err(invalid_payload(format!(
                "ui state key limit of {MAX_KEYS} reached"
            )));
        }

        if self.values.get(&args.key) == Some(&args.value) {
            return Ok(None);
        }

        self.values.insert(args.key.clone(), args.value.clone());
        Ok(Some((args.key, args.value)))
    }

    fn apply_toggle(&mut self, key: &str) -> Result<(String, bool), ErrorPayload> {
        validate_key(key)?;

        let next = match self.values.get(key) {
            Some(Value::Bool(current)) => !current,
            Some(_) => {
                return Err(invalid_payload(format!(
                    "ui state key '{key}' is not a boolean"
                )));
            }
            None => {
                if self.values.len() >= MAX_KEYS {
                    return Err(invalid_payload(format!(
                        "ui state key limit of {MAX_KEYS} reached"
                    )));
                }
                true
            }
        };

        self.values.insert(key.to_owned(), Value::Bool(next));
        Ok((key.to_owned(), next))
    }
}

fn validate_key(key: &str) -> Result<(), ErrorPayload> {
    if key.is_empty() {
        return Err(invalid_payload("ui state key must not be empty"));
    }
    if key.len() > MAX_KEY_BYTES {
        return Err(invalid_payload(format!(
            "ui state key exceeds {MAX_KEY_BYTES} bytes"
        )));
    }

    let mut bytes = key.bytes();
    let Some(first) = bytes.next() else {
        return Err(invalid_payload("ui state key must not be empty"));
    };
    if !first.is_ascii_lowercase() || !bytes.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    {
        return Err(invalid_payload(format!(
            "invalid ui state key '{key}': must start with a-z and contain only a-z, 0-9 or _"
        )));
    }

    if matches!(key, "set" | "toggle") {
        return Err(invalid_payload(format!("ui state key '{key}' is reserved")));
    }

    Ok(())
}

fn validate_value_size(value: &Value) -> Result<(), ErrorPayload> {
    let mut counter = ByteCount(0);
    if let Err(err) = serde_json::to_writer(&mut counter, value) {
        return Err(invalid_payload(format!(
            "failed to serialize ui state value: {err}"
        )));
    }
    if counter.0 > MAX_VALUE_BYTES {
        return Err(invalid_payload(format!(
            "ui state value exceeds {MAX_VALUE_BYTES} bytes"
        )));
    }
    Ok(())
}

struct ByteCount(usize);

impl io::Write for ByteCount {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn invalid_payload(message: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::InvalidPayload,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{MAX_KEY_BYTES, MAX_KEYS, MAX_VALUE_BYTES, UiState};
    use crate::broker::{Broker, ClientId, Outbound};
    use crate::envelope::{Envelope, ErrorCode, ErrorPayload, MessageType, VERSION};

    fn command_envelope(id: &str, channel: &str, payload: Value) -> Envelope {
        Envelope {
            v: VERSION,
            kind: MessageType::Command,
            id: Some(id.to_owned()),
            channel: Some(channel.to_owned()),
            payload,
        }
    }

    fn drain_all(broker: &mut Broker) -> Vec<Outbound> {
        let mut out = Vec::new();
        while let Some(item) = broker.drain_one() {
            let encoded = item.envelope.encode().expect("valid outbound envelope");
            let reparsed = Envelope::parse(&encoded).expect("roundtrip outbound envelope");
            assert_eq!(reparsed, item.envelope);
            out.push(item);
        }
        out
    }

    fn send_and_run(
        broker: &mut Broker,
        state: &mut UiState,
        client: ClientId,
        id: &str,
        channel: &str,
        payload: Value,
    ) -> Vec<Outbound> {
        broker
            .handle(client, command_envelope(id, channel, payload))
            .unwrap();
        state.run(broker);
        drain_all(broker)
    }

    fn decode_error(envelope: &Envelope) -> ErrorPayload {
        assert_eq!(envelope.kind, MessageType::Error);
        serde_json::from_value(envelope.payload.clone()).unwrap()
    }

    #[test]
    fn set_publishes_before_reply_and_skips_publish_when_unchanged() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();
        let subscriber = broker.connect();
        broker.subscribe(subscriber, "ui.*").unwrap();

        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "c1",
            "ui.set",
            json!({ "key": "launcher_open", "value": true }),
        );
        assert_eq!(out.len(), 2);

        // Event arrives before reply.
        assert_eq!(out[0].client, subscriber);
        assert_eq!(out[0].envelope.kind, MessageType::Event);
        assert_eq!(out[0].envelope.channel.as_deref(), Some("ui.launcher_open"));
        assert_eq!(out[0].envelope.payload, json!(true));

        assert_eq!(out[1].client, caller);
        assert_eq!(out[1].envelope.kind, MessageType::Reply);
        assert_eq!(out[1].envelope.id.as_deref(), Some("c1"));
        assert_eq!(out[1].envelope.payload, json!({ "ok": true }));

        // Setting the exact same value replies without publishing.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "c2",
            "ui.set",
            json!({ "key": "launcher_open", "value": true }),
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].client, caller);
        assert_eq!(out[0].envelope.kind, MessageType::Reply);
        assert_eq!(out[0].envelope.id.as_deref(), Some("c2"));
        assert_eq!(out[0].envelope.payload, json!({ "ok": true }));

        // Explicit null is accepted as a value.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "c3",
            "ui.set",
            json!({ "key": "launcher_open", "value": null }),
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].envelope.kind, MessageType::Event);
        assert_eq!(out[0].envelope.payload, Value::Null);
        assert_eq!(out[1].envelope.kind, MessageType::Reply);
    }

    #[test]
    fn toggle_flips_missing_true_false_and_rejects_non_booleans() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();
        let subscriber = broker.connect();
        broker.subscribe(subscriber, "ui.drawer_open").unwrap();

        // Missing key counts as false, becomes true.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "t1",
            "ui.toggle",
            json!({ "key": "drawer_open" }),
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].envelope.kind, MessageType::Event);
        assert_eq!(out[0].envelope.payload, json!(true));
        assert_eq!(out[1].envelope.kind, MessageType::Reply);
        assert_eq!(out[1].envelope.payload, json!({ "value": true }));

        // True -> false.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "t2",
            "ui.toggle",
            json!({ "key": "drawer_open" }),
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].envelope.payload, json!(false));
        assert_eq!(out[1].envelope.payload, json!({ "value": false }));

        // False -> true.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "t3",
            "ui.toggle",
            json!({ "key": "drawer_open" }),
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].envelope.payload, json!(true));
        assert_eq!(out[1].envelope.payload, json!({ "value": true }));

        // Non-booleans (string, number, null) fail with invalid_payload and leave value intact.
        for (idx, value) in [json!("yes"), json!(1), Value::Null]
            .into_iter()
            .enumerate()
        {
            let set_id = format!("s-{idx}");
            let tog_id = format!("t-bad-{idx}");
            let _ = send_and_run(
                &mut broker,
                &mut state,
                caller,
                &set_id,
                "ui.set",
                json!({ "key": "mixed", "value": value.clone() }),
            );

            let out = send_and_run(
                &mut broker,
                &mut state,
                caller,
                &tog_id,
                "ui.toggle",
                json!({ "key": "mixed" }),
            );
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].client, caller);
            assert_eq!(
                decode_error(&out[0].envelope).code,
                ErrorCode::InvalidPayload
            );
            assert_eq!(broker.last_value("ui.mixed"), Some(&value));
        }
    }

    #[test]
    fn late_subscribers_to_exact_key_and_wildcard_receive_current_values() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();

        let _ = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "s1",
            "ui.set",
            json!({ "key": "tab", "value": "audio" }),
        );
        let _ = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "s2",
            "ui.set",
            json!({ "key": "osd_visible", "value": false }),
        );

        let exact_sub = broker.connect();
        broker.subscribe(exact_sub, "ui.tab").unwrap();
        let out = drain_all(&mut broker);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].client, exact_sub);
        assert_eq!(out[0].envelope.channel.as_deref(), Some("ui.tab"));
        assert_eq!(out[0].envelope.payload, json!("audio"));

        let wild_sub = broker.connect();
        broker.subscribe(wild_sub, "ui.*").unwrap();
        let out = drain_all(&mut broker);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].client, wild_sub);
        assert_eq!(out[0].envelope.channel.as_deref(), Some("ui.osd_visible"));
        assert_eq!(out[0].envelope.payload, json!(false));
        assert_eq!(out[1].client, wild_sub);
        assert_eq!(out[1].envelope.channel.as_deref(), Some("ui.tab"));
        assert_eq!(out[1].envelope.payload, json!("audio"));
    }

    #[test]
    fn invalid_and_reserved_keys_are_rejected_without_changing_state() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();

        let bad_keys = [
            "", "1abc", "_abc", "MyKey", "myKey", "my-key", "a.b", "a b", "set", "toggle",
        ];

        for (i, key) in bad_keys.iter().enumerate() {
            let out = send_and_run(
                &mut broker,
                &mut state,
                caller,
                &format!("bad-set-{i}"),
                "ui.set",
                json!({ "key": key, "value": true }),
            );
            assert_eq!(out.len(), 1, "key={key:?}");
            assert_eq!(
                decode_error(&out[0].envelope).code,
                ErrorCode::InvalidPayload,
                "key={key:?}"
            );

            let out = send_and_run(
                &mut broker,
                &mut state,
                caller,
                &format!("bad-tog-{i}"),
                "ui.toggle",
                json!({ "key": key }),
            );
            assert_eq!(out.len(), 1, "key={key:?}");
            assert_eq!(
                decode_error(&out[0].envelope).code,
                ErrorCode::InvalidPayload,
                "key={key:?}"
            );
        }

        assert_eq!(broker.last_value("ui.set"), None);
        assert_eq!(broker.last_value("ui.toggle"), None);
    }

    #[test]
    fn key_length_value_size_and_key_count_limits_are_exact() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();

        // Key length: 64 passes, 65 fails.
        let key_at_limit = "a".repeat(MAX_KEY_BYTES);
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "k-ok",
            "ui.set",
            json!({ "key": key_at_limit, "value": 1 }),
        );
        assert_eq!(out[0].envelope.kind, MessageType::Reply);

        let key_over_limit = "a".repeat(MAX_KEY_BYTES + 1);
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "k-bad",
            "ui.set",
            json!({ "key": key_over_limit, "value": 1 }),
        );
        assert_eq!(
            decode_error(&out[0].envelope).code,
            ErrorCode::InvalidPayload
        );

        // Value size: 16 KiB compact JSON passes, +1 byte fails.
        // A JSON string `"..."` has 2 bytes for quotes, so inner length MAX_VALUE_BYTES - 2.
        let val_at_limit = Value::String("x".repeat(MAX_VALUE_BYTES - 2));
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "v-ok",
            "ui.set",
            json!({ "key": key_at_limit, "value": val_at_limit }),
        );
        assert_eq!(out[0].envelope.kind, MessageType::Reply);

        let val_over_limit = Value::String("x".repeat(MAX_VALUE_BYTES - 1));
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "v-bad",
            "ui.set",
            json!({ "key": key_at_limit, "value": val_over_limit }),
        );
        assert_eq!(
            decode_error(&out[0].envelope).code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(
            broker.last_value(&format!("ui.{key_at_limit}")),
            Some(&val_at_limit)
        );

        // Key count: 256 total keys pass (1 already inserted above), 257th fails.
        for i in 1..MAX_KEYS {
            let out = send_and_run(
                &mut broker,
                &mut state,
                caller,
                &format!("fill-{i}"),
                "ui.set",
                json!({ "key": format!("k_{i}"), "value": false }),
            );
            assert_eq!(out[0].envelope.kind, MessageType::Reply);
        }

        // New key at limit fails for both set and toggle.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "over-set",
            "ui.set",
            json!({ "key": "k_overflow", "value": true }),
        );
        assert_eq!(
            decode_error(&out[0].envelope).code,
            ErrorCode::InvalidPayload
        );

        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "over-tog",
            "ui.toggle",
            json!({ "key": "k_overflow" }),
        );
        assert_eq!(
            decode_error(&out[0].envelope).code,
            ErrorCode::InvalidPayload
        );

        // Existing keys can still be updated and toggled.
        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "existing-set",
            "ui.set",
            json!({ "key": "k_1", "value": true }),
        );
        assert_eq!(out[0].envelope.kind, MessageType::Reply);

        let out = send_and_run(
            &mut broker,
            &mut state,
            caller,
            "existing-tog",
            "ui.toggle",
            json!({ "key": "k_1" }),
        );
        assert_eq!(out[0].envelope.kind, MessageType::Reply);
        assert_eq!(out[0].envelope.payload, json!({ "value": false }));
    }

    #[test]
    fn queued_requests_are_applied_in_order_and_survive_disconnected_caller() {
        let mut broker = Broker::new();
        let mut state = UiState::register(&mut broker).unwrap();
        let caller = broker.connect();
        let subscriber = broker.connect();
        broker.subscribe(subscriber, "ui.*").unwrap();

        broker
            .handle(
                caller,
                command_envelope("q1", "ui.set", json!({ "key": "panel", "value": "first" })),
            )
            .unwrap();
        broker
            .handle(
                caller,
                command_envelope("q2", "ui.set", json!({ "key": "panel", "value": "second" })),
            )
            .unwrap();

        state.run(&mut broker);
        let out = drain_all(&mut broker);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].client, subscriber);
        assert_eq!(out[0].envelope.payload, json!("first"));
        assert_eq!(out[1].client, caller);
        assert_eq!(out[1].envelope.id.as_deref(), Some("q1"));
        assert_eq!(out[2].client, subscriber);
        assert_eq!(out[2].envelope.payload, json!("second"));
        assert_eq!(out[3].client, caller);
        assert_eq!(out[3].envelope.id.as_deref(), Some("q2"));

        // Disconnected caller: state is still updated and subscriber still receives event.
        broker
            .handle(
                caller,
                command_envelope(
                    "q3",
                    "ui.set",
                    json!({ "key": "panel", "value": "after_disconnect" }),
                ),
            )
            .unwrap();
        broker.disconnect(caller);
        state.run(&mut broker);

        let out = drain_all(&mut broker);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].client, subscriber);
        assert_eq!(out[0].envelope.kind, MessageType::Event);
        assert_eq!(out[0].envelope.payload, json!("after_disconnect"));
        assert_eq!(
            broker.last_value("ui.panel"),
            Some(&json!("after_disconnect"))
        );
    }
}
