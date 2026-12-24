//! Message broker: last-value cache, subscriptions and command routing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use serde_json::{Map, Value};

use crate::channel;
use crate::envelope::{
    Envelope, Error as EnvelopeError, ErrorCode, ErrorPayload, MessageType, VERSION,
};
use crate::interest::{Interest, Transition};
use crate::schema::plugins::{DROPPED, RESOLVE};
use crate::schema::{self, SchemaError};
use crate::secret::Payload;

/// Opaque identifier for a connected bus client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(u64);

/// Opaque correlation identifier for an in-flight command execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(u64);

/// Queued outbound envelope addressed to a connected client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbound {
    /// Target client receiving the envelope.
    pub client: ClientId,
    /// Validated wire envelope to deliver.
    pub envelope: Envelope,
    /// What a transport that can't keep up may do with it.
    pub delivery: Delivery,
}

/// How an [`Outbound`] behaves when its client falls behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Must arrive. A client that can't take it is disconnected, never left without it.
    Reliable,
    /// A plugin's transient event. The oldest may be dropped if the client gets a
    /// [`dropped_notice`] in its place.
    Transient,
    /// A [`dropped_notice`] for this many events. A transport may add its own drops to it.
    Dropped(u64),
}

/// Most transient plugin events that wait for one client. Draft 1.2 asks for at least 256.
pub const TRANSIENT_QUEUE: usize = 1024;

/// The `bus.dropped` event that tells a client how many transient events it missed.
pub fn dropped_notice(count: u64) -> Envelope {
    Envelope {
        v: VERSION,
        kind: MessageType::Event,
        id: None,
        channel: Some(DROPPED.to_owned()),
        payload: serde_json::json!({ "count": count }),
    }
}

/// Immediate result returned by a command handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Command succeeded immediately with a reply payload.
    Reply(Value),
    /// Command failed immediately with an error payload.
    Fail(ErrorPayload),
    /// Command will be answered later via [`Broker::complete`].
    Pending,
}

/// Callback invoked when a registered command channel receives a valid request.
pub type CommandHandler = Box<dyn FnMut(RequestId, &Value) -> Outcome>;

/// A command on a remote-owned channel (see [`Broker::register_remote_command`]) waiting to be
/// forwarded to its owner. The owner answers through [`Broker::complete`].
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteCall {
    /// Request to complete.
    pub request: RequestId,
    /// Exact command channel.
    pub channel: String,
    /// Command arguments as sent by the caller.
    pub payload: Value,
}

impl fmt::Debug for RemoteCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteCall")
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

/// Whether channels like this one may be declared at run time.
fn is_dynamic(channel: &str) -> bool {
    channel::is_plugin_channel(channel) || channel.starts_with("bus.service.")
}

struct PendingRequest {
    client: ClientId,
    envelope_id: String,
    channel: String,
    /// Answered by a remote owner: the reply has no static schema to check against.
    remote: bool,
}

/// Single-threaded message broker managing clients, event cache, subscriptions, and commands.
pub struct Broker {
    next_client_id: u64,
    next_request_id: u64,
    clients: BTreeMap<ClientId, BTreeSet<String>>,
    last_values: BTreeMap<String, Value>,
    commands: BTreeMap<String, CommandHandler>,
    pending: BTreeMap<RequestId, PendingRequest>,
    outbound: VecDeque<Outbound>,
    /// How many [`Delivery::Transient`] envelopes `outbound` holds per client.
    transient_queued: BTreeMap<ClientId, usize>,
    interest: Interest,
    transitions: VecDeque<Transition>,
    /// Run-time event channels (plugin exports, `bus.service.*`) mapped to whether they are transient.
    dynamic: BTreeMap<String, bool>,
    remote_commands: BTreeSet<String>,
    remote_calls: VecDeque<RemoteCall>,
}

impl Default for Broker {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Broker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Counts only: patterns and values can come from plugins and be sensitive.
        f.debug_struct("Broker")
            .field("clients", &self.clients.len())
            .field("last_values", &self.last_values.len())
            .field("commands", &self.commands.keys().collect::<Vec<_>>())
            .field("pending_count", &self.pending.len())
            .field("outbound_len", &self.outbound.len())
            .finish()
    }
}

impl Broker {
    /// Creates an empty broker with no connected clients, cached values, or handlers.
    pub fn new() -> Self {
        Self {
            next_client_id: 1,
            next_request_id: 1,
            clients: BTreeMap::new(),
            last_values: BTreeMap::new(),
            commands: BTreeMap::new(),
            pending: BTreeMap::new(),
            outbound: VecDeque::new(),
            transient_queued: BTreeMap::new(),
            interest: Interest::new(),
            transitions: VecDeque::new(),
            dynamic: BTreeMap::new(),
            remote_commands: BTreeSet::new(),
            remote_calls: VecDeque::new(),
        }
    }

    /// Registers a new client and returns its unique [`ClientId`].
    pub fn connect(&mut self) -> ClientId {
        let id = ClientId(self.next_client_id);
        self.next_client_id += 1;
        self.clients.insert(id, BTreeSet::new());
        id
    }

    /// Removes a client alongside its subscriptions, queued outbound messages, and pending requests.
    pub fn disconnect(&mut self, client: ClientId) {
        let Some(patterns) = self.clients.remove(&client) else {
            return;
        };
        let covered = Interest::covered_with(&patterns, self.dynamic.keys());
        self.record_interest(&covered, &BTreeSet::new());
        self.outbound.retain(|item| item.client != client);
        self.transient_queued.remove(&client);
        self.pending.retain(|_, req| req.client != client);
        let pending = &self.pending;
        self.remote_calls
            .retain(|call| pending.contains_key(&call.request));
    }

    /// Declares a run-time event channel under a [plugin root](channel::PLUGIN_ROOTS) or
    /// `bus.service.`.
    ///
    /// Declared channels accept any JSON payload and can be subscribed to. A `transient` channel
    /// delivers to current subscribers only and never enters the last-value cache. At most
    /// [`TRANSIENT_QUEUE`] such events wait per client: past that the oldest is dropped and a
    /// [`dropped_notice`] takes its place. Clients whose
    /// patterns already cover the new channel count as its watchers from now on.
    pub fn declare_channel(&mut self, channel: &str, transient: bool) -> Result<(), SchemaError> {
        if !channel::is_valid_channel(channel)
            || !is_dynamic(channel)
            || schema::is_known_channel(channel)
        {
            return Err(SchemaError {
                code: ErrorCode::BadRequest,
                message: format!(
                    "channel '{}' cannot be declared at run time",
                    channel::for_diagnostics(channel)
                ),
            });
        }
        let before = self.coverage();
        self.dynamic.insert(channel.to_owned(), transient);
        self.shift_coverage(before);
        Ok(())
    }

    /// Removes a declared channel, its cached value and its watcher counts.
    pub fn undeclare_channel(&mut self, channel: &str) {
        if !self.dynamic.contains_key(channel) {
            return;
        }
        let before = self.coverage();
        self.dynamic.remove(channel);
        self.last_values.remove(channel);
        self.shift_coverage(before);
    }

    /// Marks command `channel` as answered by a remote owner instead of an in-process handler.
    ///
    /// Valid commands queue a [`RemoteCall`] for [`drain_remote_call`](Self::drain_remote_call)
    /// and stay pending until the owner calls [`complete`](Self::complete). Only plugin channels
    /// and `plugins.resolve` can be remote.
    pub fn register_remote_command(&mut self, channel: &str) -> Result<(), SchemaError> {
        let allowed = channel::is_valid_channel(channel) && channel::is_plugin_channel(channel);
        if !allowed && channel != RESOLVE {
            return Err(SchemaError {
                code: ErrorCode::UnknownCommand,
                message: format!(
                    "channel '{}' cannot be a remote command",
                    channel::for_diagnostics(channel)
                ),
            });
        }
        self.remote_commands.insert(channel.to_owned());
        Ok(())
    }

    /// Stops routing `channel` to a remote owner. Later commands fail as unregistered.
    pub fn unregister_remote_command(&mut self, channel: &str) {
        self.remote_commands.remove(channel);
    }

    /// Pops the oldest command waiting to be forwarded to a remote owner.
    pub fn drain_remote_call(&mut self) -> Option<RemoteCall> {
        self.remote_calls.pop_front()
    }

    fn coverage(&self) -> Vec<(ClientId, BTreeSet<String>)> {
        self.clients
            .iter()
            .map(|(&c, p)| (c, Interest::covered_with(p, self.dynamic.keys())))
            .collect()
    }

    fn shift_coverage(&mut self, before: Vec<(ClientId, BTreeSet<String>)>) {
        for (client, old) in before {
            let new = self
                .clients
                .get(&client)
                .map(|p| Interest::covered_with(p, self.dynamic.keys()))
                .unwrap_or_default();
            self.record_interest(&old, &new);
        }
    }

    /// Pops the oldest queued outbound message in FIFO order.
    pub fn drain_one(&mut self) -> Option<Outbound> {
        let item = self.outbound.pop_front()?;
        if item.delivery == Delivery::Transient
            && let Some(queued) = self.transient_queued.get_mut(&item.client)
        {
            *queued -= 1;
        }
        Some(item)
    }

    /// Pops the oldest queued watched-state change in FIFO order.
    ///
    /// Each event channel yields one [`Edge::First`](crate::interest::Edge::First) when its first
    /// watcher arrives and one `Last` when its last leaves, including through disconnect.
    pub fn drain_transition(&mut self) -> Option<Transition> {
        self.transitions.pop_front()
    }

    /// Returns how many connected clients currently watch event `channel`.
    ///
    /// Always 0 for shell-defined `ui.<key>` channels, which are not counted.
    pub fn watchers(&self, channel: &str) -> usize {
        self.interest.watchers(channel)
    }

    /// Validates and broadcasts an event payload on an exact event channel, and caches it unless
    /// the channel is ephemeral.
    pub fn publish(&mut self, channel: &str, payload: Value) -> Result<(), SchemaError> {
        if !channel::is_valid_channel(channel) {
            return Err(SchemaError {
                code: ErrorCode::BadRequest,
                message: format!("invalid channel name '{channel}'"),
            });
        }
        // Only plugins' transient events may be dropped. Built-in ephemeral ones always arrive.
        let (transient, delivery) = match self.dynamic.get(channel) {
            Some(true) => (true, Delivery::Transient),
            Some(false) => (false, Delivery::Reliable),
            None => {
                schema::validate_event(channel, &payload)?;
                (schema::is_ephemeral(channel), Delivery::Reliable)
            }
        };

        let recipients: Vec<ClientId> = self
            .clients
            .iter()
            .filter_map(|(&client, patterns)| {
                patterns
                    .iter()
                    .any(|pattern| matches(pattern, channel))
                    .then_some(client)
            })
            .collect();

        for client in recipients {
            self.enqueue_event(client, channel, payload.clone(), delivery);
        }

        if !transient {
            self.last_values.insert(channel.to_owned(), payload);
        }
        Ok(())
    }

    /// Returns the most recently published payload on `channel`, if any. Always `None` for
    /// ephemeral channels.
    pub fn last_value(&self, channel: &str) -> Option<&Value> {
        self.last_values.get(channel)
    }

    /// Subscribes `client` to `pattern` and replays matching cached values in channel-name order.
    pub fn subscribe(&mut self, client: ClientId, pattern: &str) -> Result<(), ErrorPayload> {
        if !self.clients.contains_key(&client) {
            return Err(bad_request("unknown client"));
        }
        if !channel::is_valid_subscription(pattern) {
            return Err(bad_request(format!(
                "invalid subscription pattern '{pattern}'"
            )));
        }
        if !schema::is_known_subscription(pattern) && !self.is_declared_subscription(pattern) {
            return Err(ErrorPayload {
                code: ErrorCode::UnknownChannel,
                message: format!(
                    "unknown subscription channel '{}'",
                    channel::for_diagnostics(pattern)
                ),
            });
        }

        if let Some(patterns) = self.clients.get_mut(&client) {
            let before = Interest::covered_with(patterns, self.dynamic.keys());
            patterns.insert(pattern.to_owned());
            let after = Interest::covered_with(patterns, self.dynamic.keys());
            self.record_interest(&before, &after);
        }

        let cached: Vec<(String, Value)> = self
            .last_values
            .iter()
            .filter(|(ch, _)| matches(pattern, ch))
            .map(|(ch, val)| (ch.clone(), val.clone()))
            .collect();

        for (ch, val) in cached {
            self.enqueue_event(client, &ch, val, Delivery::Reliable);
        }

        Ok(())
    }

    /// Removes `pattern` from `client`'s active subscriptions if present.
    pub fn unsubscribe(&mut self, client: ClientId, pattern: &str) -> Result<(), ErrorPayload> {
        let Some(patterns) = self.clients.get_mut(&client) else {
            return Err(bad_request("unknown client"));
        };
        if !channel::is_valid_subscription(pattern) {
            return Err(bad_request(format!(
                "invalid subscription pattern '{pattern}'"
            )));
        }
        let before = Interest::covered_with(patterns, self.dynamic.keys());
        patterns.remove(pattern);
        let after = Interest::covered_with(patterns, self.dynamic.keys());
        self.record_interest(&before, &after);
        Ok(())
    }

    fn is_declared_subscription(&self, pattern: &str) -> bool {
        self.dynamic.keys().any(|channel| matches(pattern, channel))
    }

    /// Registers or replaces the handler for a built-in command channel.
    pub fn register_command(
        &mut self,
        channel: &str,
        handler: CommandHandler,
    ) -> Result<(), SchemaError> {
        if !channel::is_valid_channel(channel) {
            return Err(SchemaError {
                code: ErrorCode::BadRequest,
                message: format!("invalid channel name '{channel}'"),
            });
        }
        if !schema::is_command_channel(channel) {
            let message = if schema::is_event_channel(channel) {
                format!("channel '{channel}' is an event, not a command")
            } else {
                format!("unknown command '{channel}'")
            };
            return Err(SchemaError {
                code: ErrorCode::UnknownCommand,
                message,
            });
        }
        self.commands.insert(channel.to_owned(), handler);
        Ok(())
    }

    /// Completes a pending command execution, returning `false` if unknown, answered, or disconnected.
    pub fn complete(&mut self, request: RequestId, result: Result<Value, ErrorPayload>) -> bool {
        let Some(pending) = self.pending.remove(&request) else {
            return false;
        };
        if !self.clients.contains_key(&pending.client) {
            return false;
        }

        match result {
            Ok(reply) if pending.remote => self.enqueue(
                pending.client,
                Envelope {
                    v: VERSION,
                    kind: MessageType::Reply,
                    id: Some(pending.envelope_id),
                    channel: Some(pending.channel),
                    payload: reply,
                },
            ),
            Ok(reply) => {
                self.enqueue_reply(pending.client, pending.envelope_id, pending.channel, reply);
            }
            Err(err) => {
                self.enqueue_error(
                    pending.client,
                    pending.envelope_id,
                    Some(pending.channel),
                    err,
                );
            }
        }
        true
    }

    /// Validates and routes an inbound client envelope.
    pub fn handle(&mut self, client: ClientId, mut msg: Envelope) -> Result<(), ErrorPayload> {
        // Before any check, so that a refused password is wiped as well.
        let payload = Payload::new(msg.payload.take(), msg.channel.as_deref());
        if !self.clients.contains_key(&client) {
            return Err(bad_request("unknown client"));
        }

        // Not queued as an error envelope: it would carry the id of the command still running.
        if let Some(id) = msg.id.as_deref()
            && self
                .pending
                .values()
                .any(|req| req.client == client && req.envelope_id == id)
        {
            return Err(bad_request(format!(
                "correlation id '{id}' is already in use"
            )));
        }

        if let Err(err) = msg.validate() {
            return self.finish_error(client, msg.id, msg.channel, envelope_error_payload(err));
        }

        match msg.kind {
            MessageType::Subscribe => {
                let Some(pattern) = msg.channel.as_deref() else {
                    return self.finish_error(
                        client,
                        msg.id,
                        None,
                        bad_request("missing required channel"),
                    );
                };
                match self.subscribe(client, pattern) {
                    Ok(()) => Ok(()),
                    Err(err) => self.finish_error(client, msg.id, msg.channel, err),
                }
            }
            MessageType::Unsubscribe => {
                let Some(pattern) = msg.channel.as_deref() else {
                    return self.finish_error(
                        client,
                        msg.id,
                        None,
                        bad_request("missing required channel"),
                    );
                };
                match self.unsubscribe(client, pattern) {
                    Ok(()) => Ok(()),
                    Err(err) => self.finish_error(client, msg.id, msg.channel, err),
                }
            }
            MessageType::Command => self.handle_command(client, msg, payload),
            MessageType::Event
            | MessageType::Reply
            | MessageType::Error
            | MessageType::Identify => self.finish_error(
                client,
                msg.id,
                msg.channel,
                bad_request("unsupported message type"),
            ),
        }
    }

    fn handle_command(
        &mut self,
        client: ClientId,
        msg: Envelope,
        payload: Payload,
    ) -> Result<(), ErrorPayload> {
        let Some(envelope_id) = msg.id else {
            return Err(bad_request("missing required correlation id"));
        };
        let Some(channel) = msg.channel else {
            return self.finish_error(
                client,
                Some(envelope_id),
                None,
                bad_request("missing required channel"),
            );
        };

        if self.remote_commands.contains(&channel) {
            let typed = schema::is_command_channel(&channel);
            if typed && let Err(err) = schema::validate_command(&channel, payload.get()) {
                return self.finish_error(client, Some(envelope_id), Some(channel), err.into());
            }
            let request = RequestId(self.next_request_id);
            self.next_request_id += 1;
            self.remote_calls.push_back(RemoteCall {
                request,
                channel: channel.clone(),
                payload: payload.take(),
            });
            self.pending.insert(
                request,
                PendingRequest {
                    client,
                    envelope_id,
                    channel,
                    remote: !typed,
                },
            );
            return Ok(());
        }

        if let Err(err) = schema::validate_command(&channel, payload.get()) {
            return self.finish_error(client, Some(envelope_id), Some(channel), err.into());
        }

        let Some(handler) = self.commands.get_mut(&channel) else {
            let message = format!("no handler registered for command '{channel}'");
            return self.finish_error(
                client,
                Some(envelope_id),
                Some(channel),
                ErrorPayload {
                    code: ErrorCode::HandlerNotRegistered,
                    message,
                },
            );
        };

        let request_id = RequestId(self.next_request_id);
        self.next_request_id += 1;
        let outcome = handler(request_id, payload.get());

        match outcome {
            Outcome::Reply(reply) => {
                self.enqueue_reply(client, envelope_id, channel, reply);
            }
            Outcome::Fail(err) => {
                self.enqueue_error(client, envelope_id, Some(channel), err);
            }
            Outcome::Pending => {
                self.pending.insert(
                    request_id,
                    PendingRequest {
                        client,
                        envelope_id,
                        channel,
                        remote: false,
                    },
                );
            }
        }

        Ok(())
    }

    fn finish_error(
        &mut self,
        client: ClientId,
        id: Option<String>,
        channel: Option<String>,
        err: ErrorPayload,
    ) -> Result<(), ErrorPayload> {
        match id {
            Some(id) => {
                self.enqueue_error(client, id, channel, err);
                Ok(())
            }
            None => Err(err),
        }
    }

    fn record_interest(&mut self, before: &BTreeSet<String>, after: &BTreeSet<String>) {
        let changes = self.interest.update(before, after);
        self.transitions.extend(changes);
    }

    fn enqueue_event(
        &mut self,
        client: ClientId,
        channel: &str,
        payload: Value,
        delivery: Delivery,
    ) {
        if delivery == Delivery::Transient {
            let queued = self.transient_queued.entry(client).or_insert(0);
            if *queued < TRANSIENT_QUEUE {
                *queued += 1;
            } else {
                self.drop_oldest_transient(client);
            }
        }
        self.outbound.push_back(Outbound {
            client,
            envelope: Envelope {
                v: VERSION,
                kind: MessageType::Event,
                id: None,
                channel: Some(channel.to_owned()),
                payload,
            },
            delivery,
        });
    }

    /// Drops `client`'s oldest queued transient event and counts it in the notice that stands
    /// where the gap starts.
    fn drop_oldest_transient(&mut self, client: ClientId) {
        let mut notice = None;
        for (at, item) in self.outbound.iter_mut().enumerate() {
            if item.client != client {
                continue;
            }
            match item.delivery {
                Delivery::Dropped(count) => notice = Some((at, count)),
                Delivery::Transient => {
                    let (count, slot) = match notice {
                        Some((slot, count)) => (count + 1, slot),
                        None => (1, at),
                    };
                    self.outbound[slot].envelope = dropped_notice(count);
                    self.outbound[slot].delivery = Delivery::Dropped(count);
                    if slot != at {
                        self.outbound.remove(at);
                    }
                    return;
                }
                Delivery::Reliable => {}
            }
        }
    }

    fn enqueue_reply(&mut self, client: ClientId, id: String, channel: String, reply: Value) {
        match schema::validate_reply(&channel, &reply) {
            Ok(()) => self.enqueue(
                client,
                Envelope {
                    v: VERSION,
                    kind: MessageType::Reply,
                    id: Some(id),
                    channel: Some(channel),
                    payload: reply,
                },
            ),
            Err(err) => self.enqueue_error(
                client,
                id,
                Some(channel),
                ErrorPayload {
                    code: ErrorCode::Internal,
                    message: err.message,
                },
            ),
        }
    }

    fn enqueue_error(
        &mut self,
        client: ClientId,
        id: String,
        channel: Option<String>,
        err: ErrorPayload,
    ) {
        let valid_channel = channel.filter(|ch| channel::is_valid_channel(ch));
        self.enqueue(
            client,
            Envelope {
                v: VERSION,
                kind: MessageType::Error,
                id: Some(id),
                channel: valid_channel,
                payload: error_payload_value(err),
            },
        );
    }

    fn enqueue(&mut self, client: ClientId, envelope: Envelope) {
        self.outbound.push_back(Outbound {
            client,
            envelope,
            delivery: Delivery::Reliable,
        });
    }
}

/// Returns `true` if subscription `pattern` matches exact `channel`.
pub fn matches(pattern: &str, channel: &str) -> bool {
    if !channel::is_valid_subscription(pattern) || !channel::is_valid_channel(channel) {
        return false;
    }
    match pattern.strip_suffix(".*") {
        Some(prefix) => channel
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('.')),
        None => pattern == channel,
    }
}

fn bad_request(message: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::BadRequest,
        message: message.into(),
    }
}

fn envelope_error_payload(err: EnvelopeError) -> ErrorPayload {
    let code = match err {
        EnvelopeError::UnsupportedVersion(_) => ErrorCode::UnsupportedVersion,
        EnvelopeError::Json(_)
        | EnvelopeError::InvalidChannel
        | EnvelopeError::MissingChannel
        | EnvelopeError::MissingCorrelationId => ErrorCode::BadRequest,
    };
    ErrorPayload {
        code,
        message: err.to_string(),
    }
}

const fn error_code_str(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::BadRequest => "bad_request",
        ErrorCode::UnsupportedVersion => "unsupported_version",
        ErrorCode::UnknownChannel => "unknown_channel",
        ErrorCode::UnknownCommand => "unknown_command",
        ErrorCode::HandlerNotRegistered => "handler_not_registered",
        ErrorCode::InvalidPayload => "invalid_payload",
        ErrorCode::Internal => "internal",
    }
}

fn error_payload_value(err: ErrorPayload) -> Value {
    let mut map = Map::with_capacity(2);
    map.insert(
        String::from("code"),
        Value::String(String::from(error_code_str(err.code))),
    );
    map.insert(String::from("message"), Value::String(err.message));
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use serde_json::{Value, json};

    use super::{Broker, Outbound, Outcome, RequestId, matches};
    use crate::envelope::{Envelope, ErrorCode, ErrorPayload, MessageType, VERSION};

    fn monitors_payload(connector: &str) -> Value {
        json!({
            "monitors": [
                {
                    "id": 1,
                    "connector": connector,
                    "x": 0,
                    "y": 0,
                    "width": 2560,
                    "height": 1440,
                    "scale": 1.25
                }
            ]
        })
    }

    fn drain_checked(broker: &mut Broker) -> Option<Outbound> {
        let item = broker.drain_one()?;
        let bytes = item
            .envelope
            .encode()
            .expect("every queued envelope must validate and encode");
        let reparsed = Envelope::parse(&bytes).expect("encoded envelope must parse back");
        assert_eq!(reparsed, item.envelope);
        Some(item)
    }

    fn expect_outbound(broker: &mut Broker) -> Outbound {
        drain_checked(broker).expect("expected queued outbound message")
    }

    fn decode_error(envelope: &Envelope) -> ErrorPayload {
        assert_eq!(envelope.kind, MessageType::Error);
        serde_json::from_value(envelope.payload.clone()).expect("valid error payload")
    }

    #[test]
    fn matching_supports_exact_channels_and_trailing_wildcard_prefixes() {
        assert!(matches("shell.monitors", "shell.monitors"));
        assert!(!matches("shell.monitors", "config.settings"));
        assert!(matches("shell.*", "shell.monitors"));
        assert!(matches("shell.*", "shell.surface.set_visible"));
        assert!(!matches("shell.*", "shell"));
        assert!(!matches("shell.*", "shell_extra.monitors"));
        assert!(!matches("shell.*", "config.settings"));
        assert!(!matches(".*", ".monitors"));
        assert!(!matches("shell.*", "shell.*"));
    }

    #[test]
    fn publish_queues_events_for_exact_and_prefix_subscribers() {
        let mut broker = Broker::new();
        let ui_a = broker.connect();
        let ui_b = broker.connect();
        let ui_c = broker.connect();

        broker.subscribe(ui_a, "shell.monitors").unwrap();
        broker.subscribe(ui_b, "shell.*").unwrap();
        broker.subscribe(ui_c, "config.*").unwrap();

        let payload = monitors_payload("DP-1");
        broker.publish("shell.monitors", payload.clone()).unwrap();
        assert_eq!(broker.last_value("shell.monitors"), Some(&payload));

        let first = expect_outbound(&mut broker);
        assert_eq!(first.client, ui_a);
        assert_eq!(first.envelope.kind, MessageType::Event);
        assert_eq!(first.envelope.id, None);
        assert_eq!(first.envelope.channel.as_deref(), Some("shell.monitors"));
        assert_eq!(first.envelope.payload, payload);

        let second = expect_outbound(&mut broker);
        assert_eq!(second.client, ui_b);
        assert_eq!(second.envelope.kind, MessageType::Event);
        assert_eq!(second.envelope.channel.as_deref(), Some("shell.monitors"));
        assert_eq!(second.envelope.payload, payload);

        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn subscribe_replays_cached_last_values_only_to_new_subscriber_in_channel_order() {
        let mut broker = Broker::new();
        let existing = broker.connect();
        broker.subscribe(existing, "config.*").unwrap();

        let settings = json!({ "theme": "mocha" });
        let error = json!({ "message": "bad syntax", "path": "config.toml" });

        // Publish in reverse alphabetical order to verify replay sorts by channel name.
        broker.publish("config.settings", settings.clone()).unwrap();
        broker.publish("config.error", error.clone()).unwrap();

        // Drain the live deliveries to the existing subscriber.
        assert_eq!(expect_outbound(&mut broker).client, existing);
        assert_eq!(expect_outbound(&mut broker).client, existing);
        assert_eq!(drain_checked(&mut broker), None);

        let late_joiner = broker.connect();
        broker.subscribe(late_joiner, "config.*").unwrap();

        let first = expect_outbound(&mut broker);
        assert_eq!(first.client, late_joiner);
        assert_eq!(first.envelope.kind, MessageType::Event);
        assert_eq!(first.envelope.channel.as_deref(), Some("config.error"));
        assert_eq!(first.envelope.payload, error);

        let second = expect_outbound(&mut broker);
        assert_eq!(second.client, late_joiner);
        assert_eq!(second.envelope.kind, MessageType::Event);
        assert_eq!(second.envelope.channel.as_deref(), Some("config.settings"));
        assert_eq!(second.envelope.payload, settings);

        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn command_handlers_emit_correlated_replies_and_support_replacement() {
        let mut broker = Broker::new();
        let client = broker.connect();

        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(|_req, args| {
                    let visible = args["visible"].as_bool().unwrap_or(false);
                    Outcome::Reply(json!({ "ok": visible }))
                }),
            )
            .unwrap();

        let inbound = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-1","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, inbound).unwrap();

        let reply = expect_outbound(&mut broker);
        assert_eq!(reply.client, client);
        assert_eq!(reply.envelope.kind, MessageType::Reply);
        assert_eq!(reply.envelope.id.as_deref(), Some("cmd-1"));
        assert_eq!(
            reply.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(reply.envelope.payload, json!({ "ok": true }));

        // Re-registering replaces the existing handler.
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(|_req, _args| Outcome::Reply(json!({ "ok": false }))),
            )
            .unwrap();

        let second = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-2","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, second).unwrap();

        let replaced = expect_outbound(&mut broker);
        assert_eq!(replaced.envelope.id.as_deref(), Some("cmd-2"));
        assert_eq!(replaced.envelope.payload, json!({ "ok": false }));
    }

    #[test]
    fn handler_failures_and_missing_handlers_emit_correlated_errors() {
        let mut broker = Broker::new();
        let client = broker.connect();

        // Valid command channel with no registered handler -> handler_not_registered.
        let unhandled = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-0","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, unhandled).unwrap();

        let missing = expect_outbound(&mut broker);
        assert_eq!(missing.client, client);
        assert_eq!(missing.envelope.id.as_deref(), Some("cmd-0"));
        assert_eq!(
            missing.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(
            decode_error(&missing.envelope).code,
            ErrorCode::HandlerNotRegistered
        );

        // Registered handler returning Outcome::Fail -> exact ErrorPayload correlated by id.
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(|_req, _args| {
                    Outcome::Fail(ErrorPayload {
                        code: ErrorCode::Internal,
                        message: String::from("surface unavailable"),
                    })
                }),
            )
            .unwrap();

        let failing = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-2","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, failing).unwrap();

        let failed = expect_outbound(&mut broker);
        assert_eq!(failed.client, client);
        assert_eq!(failed.envelope.id.as_deref(), Some("cmd-2"));
        assert_eq!(
            failed.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(
            decode_error(&failed.envelope),
            ErrorPayload {
                code: ErrorCode::Internal,
                message: String::from("surface unavailable"),
            }
        );

        // Unknown command -> unknown_command.
        let unknown = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-3","channel":"shell.surface.unknown","payload":{}}"#,
        )
        .unwrap();
        broker.handle(client, unknown).unwrap();

        let unknown_out = expect_outbound(&mut broker);
        assert_eq!(unknown_out.envelope.id.as_deref(), Some("cmd-3"));
        assert_eq!(
            decode_error(&unknown_out.envelope).code,
            ErrorCode::UnknownCommand
        );
    }

    #[test]
    fn broker_rejects_unknown_channels_and_invalid_event_payloads() {
        let mut broker = Broker::new();

        assert_eq!(
            broker.publish("shell.unknown", json!({})).unwrap_err().code,
            ErrorCode::UnknownChannel
        );
        assert_eq!(
            broker
                .publish("shell.surface.set_visible", json!({}))
                .unwrap_err()
                .code,
            ErrorCode::UnknownChannel
        );
        assert_eq!(
            broker.publish("shell.*", json!({})).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert_eq!(
            broker
                .publish("shell.monitors", json!({ "wrong": [] }))
                .unwrap_err()
                .code,
            ErrorCode::InvalidPayload
        );
        assert_eq!(broker.last_value("shell.monitors"), None);

        assert_eq!(
            broker
                .register_command("shell.monitors", Box::new(|_, _| Outcome::Reply(json!({}))),)
                .unwrap_err()
                .code,
            ErrorCode::UnknownCommand
        );
        assert_eq!(
            broker
                .register_command("Bad!", Box::new(|_, _| Outcome::Reply(json!({}))))
                .unwrap_err()
                .code,
            ErrorCode::BadRequest
        );
    }

    #[test]
    fn invalid_command_payload_or_missing_id_does_not_invoke_handler() {
        let mut broker = Broker::new();
        let client = broker.connect();

        let (called_tx, called_rx) = mpsc::channel::<()>();
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |_req, _args| {
                    called_tx.send(()).unwrap();
                    Outcome::Reply(json!({ "ok": true }))
                }),
            )
            .unwrap();

        // Wrong argument shape: correlated invalid_payload queued, handler not invoked.
        let bad_args = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-3","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":"yes"}}"#,
        )
        .unwrap();
        broker.handle(client, bad_args).unwrap();

        let err = expect_outbound(&mut broker);
        assert_eq!(err.client, client);
        assert_eq!(err.envelope.id.as_deref(), Some("cmd-3"));
        assert_eq!(
            err.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(decode_error(&err.envelope).code, ErrorCode::InvalidPayload);
        assert_eq!(drain_checked(&mut broker), None);
        assert_eq!(called_rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        // Command without correlation id: returned as Err(bad_request), handler not invoked.
        let no_id = Envelope::parse_str(
            r#"{"v":1,"type":"command","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        let direct_err = broker.handle(client, no_id).unwrap_err();
        assert_eq!(direct_err.code, ErrorCode::BadRequest);
        assert_eq!(drain_checked(&mut broker), None);
        assert_eq!(called_rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        // Valid command invokes the handler once.
        let valid = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"cmd-4","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, valid).unwrap();
        let ok_reply = expect_outbound(&mut broker);
        assert_eq!(ok_reply.envelope.kind, MessageType::Reply);
        assert_eq!(called_rx.try_recv(), Ok(()));
        assert_eq!(called_rx.try_recv(), Err(mpsc::TryRecvError::Empty));
    }

    #[test]
    fn two_clients_with_same_envelope_id_completed_in_reverse_order() {
        let mut broker = Broker::new();
        let client_a = broker.connect();
        let client_b = broker.connect();

        let (tx, rx) = mpsc::channel::<RequestId>();
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |req, _args| {
                    tx.send(req).unwrap();
                    Outcome::Pending
                }),
            )
            .unwrap();

        let cmd_a = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"same-id","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        let cmd_b = cmd_a.clone();

        broker.handle(client_a, cmd_a).unwrap();
        broker.handle(client_b, cmd_b).unwrap();
        assert_eq!(drain_checked(&mut broker), None);

        let req_a = rx.recv().unwrap();
        let req_b = rx.recv().unwrap();
        assert_ne!(req_a, req_b);

        // Complete in reverse order: B first (reply false), A second (error).
        assert!(broker.complete(req_b, Ok(json!({ "ok": false }))));
        assert!(broker.complete(
            req_a,
            Err(ErrorPayload {
                code: ErrorCode::Internal,
                message: String::from("failed for A"),
            }),
        ));

        let first = expect_outbound(&mut broker);
        assert_eq!(first.client, client_b);
        assert_eq!(first.envelope.kind, MessageType::Reply);
        assert_eq!(first.envelope.id.as_deref(), Some("same-id"));
        assert_eq!(first.envelope.payload, json!({ "ok": false }));

        let second = expect_outbound(&mut broker);
        assert_eq!(second.client, client_a);
        assert_eq!(second.envelope.kind, MessageType::Error);
        assert_eq!(second.envelope.id.as_deref(), Some("same-id"));
        assert_eq!(decode_error(&second.envelope).message, "failed for A");

        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn a_pending_correlation_id_cannot_be_reused_by_the_same_client() {
        let mut broker = Broker::new();
        let client = broker.connect();
        let (tx, rx) = mpsc::channel::<RequestId>();
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |req, _args| {
                    tx.send(req).unwrap();
                    Outcome::Pending
                }),
            )
            .unwrap();
        let cmd = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"a","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();

        broker.handle(client, cmd.clone()).unwrap();
        let first = rx.recv().unwrap();
        let err = broker.handle(client, cmd.clone()).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert!(
            rx.try_recv().is_err(),
            "the second handler call must not run"
        );
        assert_eq!(drain_checked(&mut broker), None);

        // Any other message with that id is refused too, before it can queue an error.
        let sub =
            Envelope::parse_str(r#"{"v":1,"type":"subscribe","id":"a","channel":"shell.unknown"}"#)
                .unwrap();
        assert_eq!(
            broker.handle(client, sub).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert_eq!(drain_checked(&mut broker), None);

        assert!(broker.complete(first, Ok(json!({ "ok": true }))));
        assert_eq!(
            expect_outbound(&mut broker).envelope.kind,
            MessageType::Reply
        );

        // Answered, so the id is free again.
        broker.handle(client, cmd).unwrap();
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn pending_command_completed_via_worker_thread() {
        let mut broker = Broker::new();
        let client = broker.connect();

        let (work_tx, work_rx) = mpsc::channel::<(RequestId, bool)>();
        let (done_tx, done_rx) = mpsc::channel::<(RequestId, Value)>();

        let worker = thread::spawn(move || {
            let (request_id, visible) = work_rx.recv().unwrap();
            done_tx
                .send((request_id, json!({ "ok": visible })))
                .unwrap();
        });

        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |req, args| {
                    let visible = args["visible"].as_bool().unwrap();
                    work_tx.send((req, visible)).unwrap();
                    Outcome::Pending
                }),
            )
            .unwrap();

        let cmd = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"async-1","channel":"shell.surface.set_visible","payload":{"name":"osd","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, cmd).unwrap();
        assert_eq!(drain_checked(&mut broker), None);

        let (completed_id, reply_payload) = done_rx.recv().unwrap();
        worker.join().unwrap();

        assert!(broker.complete(completed_id, Ok(reply_payload)));

        let out = expect_outbound(&mut broker);
        assert_eq!(out.client, client);
        assert_eq!(out.envelope.kind, MessageType::Reply);
        assert_eq!(out.envelope.id.as_deref(), Some("async-1"));
        assert_eq!(
            out.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(out.envelope.payload, json!({ "ok": true }));
    }

    #[test]
    fn complete_twice_unknown_or_after_disconnect_returns_false_and_queues_nothing() {
        let mut broker = Broker::new();
        let client_a = broker.connect();
        let client_b = broker.connect();

        let (tx, rx) = mpsc::channel::<RequestId>();
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |req, args| {
                    tx.send(req).unwrap();
                    if args["name"] == "immediate" {
                        Outcome::Reply(json!({ "ok": true }))
                    } else {
                        Outcome::Pending
                    }
                }),
            )
            .unwrap();

        // Immediate command's RequestId is already answered -> complete returns false.
        let immediate = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"imm-1","channel":"shell.surface.set_visible","payload":{"name":"immediate","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client_a, immediate).unwrap();
        let imm_req = rx.recv().unwrap();
        let _ = expect_outbound(&mut broker);
        assert!(!broker.complete(imm_req, Ok(json!({ "ok": true }))));
        assert_eq!(drain_checked(&mut broker), None);

        // Pending command completed twice -> second complete returns false and queues nothing.
        let pending_a = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"pend-a","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client_a, pending_a).unwrap();
        let req_a = rx.recv().unwrap();

        assert!(broker.complete(req_a, Ok(json!({ "ok": true }))));
        let _ = expect_outbound(&mut broker);
        assert!(!broker.complete(req_a, Ok(json!({ "ok": false }))));
        assert_eq!(drain_checked(&mut broker), None);

        // Pending command whose client disconnects before completion -> returns false, queues nothing.
        let pending_b = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"pend-b","channel":"shell.surface.set_visible","payload":{"name":"bar","visible":false}}"#,
        )
        .unwrap();
        broker.handle(client_b, pending_b).unwrap();
        let req_b = rx.recv().unwrap();

        broker.disconnect(client_b);
        assert!(!broker.complete(req_b, Ok(json!({ "ok": true }))));
        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn invalid_reply_becomes_internal_error_for_immediate_and_completed_commands() {
        let mut broker = Broker::new();
        let client = broker.connect();

        let (tx, rx) = mpsc::channel::<RequestId>();
        broker
            .register_command(
                "shell.surface.set_visible",
                Box::new(move |req, args| {
                    if args["name"] == "sync_bad" {
                        Outcome::Reply(json!({ "ok": "not-a-bool" }))
                    } else {
                        tx.send(req).unwrap();
                        Outcome::Pending
                    }
                }),
            )
            .unwrap();

        // Immediate invalid reply -> internal error.
        let sync_cmd = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"bad-reply-1","channel":"shell.surface.set_visible","payload":{"name":"sync_bad","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, sync_cmd).unwrap();

        let sync_out = expect_outbound(&mut broker);
        assert_eq!(sync_out.client, client);
        assert_eq!(sync_out.envelope.id.as_deref(), Some("bad-reply-1"));
        assert_eq!(
            sync_out.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(decode_error(&sync_out.envelope).code, ErrorCode::Internal);

        // Completed invalid reply -> complete returns true, queues internal error.
        let async_cmd = Envelope::parse_str(
            r#"{"v":1,"type":"command","id":"bad-reply-2","channel":"shell.surface.set_visible","payload":{"name":"async_bad","visible":true}}"#,
        )
        .unwrap();
        broker.handle(client, async_cmd).unwrap();
        let req_id = rx.recv().unwrap();

        assert!(broker.complete(req_id, Ok(json!({ "unexpected": 123 }))));

        let async_out = expect_outbound(&mut broker);
        assert_eq!(async_out.client, client);
        assert_eq!(async_out.envelope.id.as_deref(), Some("bad-reply-2"));
        assert_eq!(
            async_out.envelope.channel.as_deref(),
            Some("shell.surface.set_visible")
        );
        assert_eq!(decode_error(&async_out.envelope).code, ErrorCode::Internal);
        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn overlapping_subscriptions_deliver_once_and_repeat_subscription_replays() {
        let mut broker = Broker::new();
        let client = broker.connect();

        broker.subscribe(client, "shell.monitors").unwrap();
        broker.subscribe(client, "shell.*").unwrap();

        let first_payload = monitors_payload("DP-1");
        broker
            .publish("shell.monitors", first_payload.clone())
            .unwrap();

        // Delivered once despite matching both `shell.monitors` and `shell.*`.
        let once = expect_outbound(&mut broker);
        assert_eq!(once.client, client);
        assert_eq!(once.envelope.payload, first_payload);
        assert_eq!(drain_checked(&mut broker), None);

        // Repeat subscription replays the cached value without adding a duplicate entry.
        broker.subscribe(client, "shell.monitors").unwrap();
        let replayed = expect_outbound(&mut broker);
        assert_eq!(replayed.client, client);
        assert_eq!(replayed.envelope.payload, first_payload);
        assert_eq!(drain_checked(&mut broker), None);

        // A single unsubscribe per pattern removes all matching subscriptions.
        broker.unsubscribe(client, "shell.monitors").unwrap();
        broker.unsubscribe(client, "shell.*").unwrap();
        // Unsubscribing when not subscribed is fine.
        broker.unsubscribe(client, "shell.monitors").unwrap();

        broker
            .publish("shell.monitors", monitors_payload("eDP-1"))
            .unwrap();
        assert_eq!(drain_checked(&mut broker), None);
    }

    #[test]
    fn disconnect_drops_subscriptions_and_queued_messages_of_that_client_only() {
        let mut broker = Broker::new();
        let client_a = broker.connect();
        let client_b = broker.connect();

        broker.subscribe(client_a, "shell.monitors").unwrap();
        broker.subscribe(client_b, "shell.monitors").unwrap();

        let first_payload = monitors_payload("DP-1");
        broker
            .publish("shell.monitors", first_payload.clone())
            .unwrap();

        // Both clients currently have one queued event; disconnecting A drops only A's event.
        broker.disconnect(client_a);

        let remaining = expect_outbound(&mut broker);
        assert_eq!(remaining.client, client_b);
        assert_eq!(remaining.envelope.payload, first_payload);
        assert_eq!(drain_checked(&mut broker), None);

        // Subsequent publishes go only to B.
        let second_payload = monitors_payload("HDMI-A-1");
        broker
            .publish("shell.monitors", second_payload.clone())
            .unwrap();

        let next = expect_outbound(&mut broker);
        assert_eq!(next.client, client_b);
        assert_eq!(next.envelope.payload, second_payload);
        assert_eq!(drain_checked(&mut broker), None);

        // Disconnected client id is never reused and is rejected as unknown.
        let client_c = broker.connect();
        assert_ne!(client_c, client_a);
        assert_ne!(client_c, client_b);
        assert_eq!(
            broker
                .subscribe(client_a, "shell.monitors")
                .unwrap_err()
                .code,
            ErrorCode::BadRequest
        );
        assert_eq!(
            broker
                .unsubscribe(client_a, "shell.monitors")
                .unwrap_err()
                .code,
            ErrorCode::BadRequest
        );
    }

    #[test]
    fn errors_without_id_are_returned_and_with_id_are_queued_with_valid_channels_only() {
        let mut broker = Broker::new();
        let client = broker.connect();

        // 1. Unknown exact subscription without id -> returned as Err, nothing queued.
        let sub_no_id = Envelope {
            v: VERSION,
            kind: MessageType::Subscribe,
            id: None,
            channel: Some(String::from("shell.unknown")),
            payload: Value::Null,
        };
        assert_eq!(
            broker.handle(client, sub_no_id).unwrap_err().code,
            ErrorCode::UnknownChannel
        );
        assert_eq!(drain_checked(&mut broker), None);

        // 2. Unknown exact subscription with id -> queued with id and exact channel preserved.
        let sub_with_id = Envelope {
            v: VERSION,
            kind: MessageType::Subscribe,
            id: Some(String::from("sub-1")),
            channel: Some(String::from("shell.unknown")),
            payload: Value::Null,
        };
        broker.handle(client, sub_with_id).unwrap();
        let err_exact = expect_outbound(&mut broker);
        assert_eq!(err_exact.client, client);
        assert_eq!(err_exact.envelope.id.as_deref(), Some("sub-1"));
        assert_eq!(err_exact.envelope.channel.as_deref(), Some("shell.unknown"));
        assert_eq!(
            decode_error(&err_exact.envelope).code,
            ErrorCode::UnknownChannel
        );

        // 3. Unknown wildcard subscription with id -> queued with channel omitted so Error validates.
        let sub_wildcard_id = Envelope {
            v: VERSION,
            kind: MessageType::Subscribe,
            id: Some(String::from("sub-2")),
            channel: Some(String::from("unknown.*")),
            payload: Value::Null,
        };
        broker.handle(client, sub_wildcard_id).unwrap();
        let err_wildcard = expect_outbound(&mut broker);
        assert_eq!(err_wildcard.envelope.id.as_deref(), Some("sub-2"));
        assert_eq!(err_wildcard.envelope.channel, None);
        assert_eq!(
            decode_error(&err_wildcard.envelope).code,
            ErrorCode::UnknownChannel
        );

        // 4. Malformed channel in raw Envelope with id -> queued BadRequest with channel omitted.
        let malformed_with_id = Envelope {
            v: VERSION,
            kind: MessageType::Unsubscribe,
            id: Some(String::from("unsub-bad")),
            channel: Some(String::from("Invalid Channel!")),
            payload: Value::Null,
        };
        broker.handle(client, malformed_with_id).unwrap();
        let err_malformed = expect_outbound(&mut broker);
        assert_eq!(err_malformed.envelope.id.as_deref(), Some("unsub-bad"));
        assert_eq!(err_malformed.envelope.channel, None);
        assert_eq!(
            decode_error(&err_malformed.envelope).code,
            ErrorCode::BadRequest
        );

        // 5. Unsupported message type (Identify) without id vs with id.
        let identify_no_id = Envelope::new(MessageType::Identify);
        assert_eq!(
            broker.handle(client, identify_no_id).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert_eq!(drain_checked(&mut broker), None);

        let mut identify_with_id = Envelope::new(MessageType::Identify);
        identify_with_id.id = Some(String::from("id-1"));
        broker.handle(client, identify_with_id).unwrap();
        let err_identify = expect_outbound(&mut broker);
        assert_eq!(err_identify.envelope.id.as_deref(), Some("id-1"));
        assert_eq!(
            decode_error(&err_identify.envelope).code,
            ErrorCode::BadRequest
        );

        // 6. Unsupported protocol version without id vs with id.
        let bad_ver_no_id = Envelope {
            v: 99,
            kind: MessageType::Subscribe,
            id: None,
            channel: Some(String::from("shell.monitors")),
            payload: Value::Null,
        };
        assert_eq!(
            broker.handle(client, bad_ver_no_id).unwrap_err().code,
            ErrorCode::UnsupportedVersion
        );

        let bad_ver_with_id = Envelope {
            v: 99,
            kind: MessageType::Subscribe,
            id: Some(String::from("ver-1")),
            channel: Some(String::from("shell.monitors")),
            payload: Value::Null,
        };
        broker.handle(client, bad_ver_with_id).unwrap();
        let err_ver = expect_outbound(&mut broker);
        assert_eq!(err_ver.envelope.id.as_deref(), Some("ver-1"));
        assert_eq!(err_ver.envelope.channel.as_deref(), Some("shell.monitors"));
        assert_eq!(
            decode_error(&err_ver.envelope).code,
            ErrorCode::UnsupportedVersion
        );
    }

    #[test]
    fn ephemeral_events_reach_current_subscribers_only() {
        let mut broker = Broker::new();
        let early = broker.connect();
        broker.subscribe(early, "notifications.*").unwrap();
        let closed = json!({ "id": 7, "reason": "expired" });
        broker
            .publish("notifications.closed", closed.clone())
            .unwrap();
        let out = broker.drain_one().unwrap();
        assert_eq!((out.client, out.envelope.payload), (early, closed));

        let late = broker.connect();
        broker.subscribe(late, "notifications.*").unwrap();
        broker.subscribe(late, "notifications.closed").unwrap();
        assert_eq!(broker.drain_one(), None);
        assert_eq!(broker.last_value("notifications.closed"), None);
    }
}
