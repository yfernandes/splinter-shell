//! Typed IPC schema registry and payload validation.

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use ts_rs::TS;

use crate::channel;
use crate::envelope::{ErrorCode, ErrorPayload};

macro_rules! schema_modules {
    ($($module:ident),* $(,)?) => {
        $(pub mod $module;)*

        const EVENT_GROUPS: &[&[EventSpec]] = &[
            $($module::EVENTS,)*
        ];

        const COMMAND_GROUPS: &[&[CommandSpec]] = &[
            $($module::COMMANDS,)*
        ];
    };
}

schema_modules!(
    shell,
    apps,
    audio,
    bluetooth,
    brightness,
    dev,
    fs,
    hyprland,
    image,
    media,
    network,
    notifications,
    plugins,
    power,
    session,
    system,
    tray,
    toplevels,
    idle,
    screen,
    session_lock,
    auth,
    polkit,
    greetd,
);

/// Error returned when a channel name or JSON payload fails schema validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// Machine-readable wire error classification.
    pub code: ErrorCode,
    /// Human-readable description of the validation failure.
    pub message: String,
}

impl SchemaError {
    /// Converts this validation error into a wire [`ErrorPayload`].
    pub fn into_error_payload(self) -> ErrorPayload {
        ErrorPayload {
            code: self.code,
            message: self.message,
        }
    }
}

impl From<SchemaError> for ErrorPayload {
    fn from(err: SchemaError) -> Self {
        err.into_error_payload()
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SchemaError {}

/// Registered event channel and its payload validator.
#[derive(Clone, Copy)]
pub struct EventSpec {
    /// Exact event channel name, or `prefix.*` for names the shell defines.
    pub channel: &'static str,
    /// Whether an event reports something that happened, rather than how things are now.
    /// The broker doesn't keep such an event for later subscribers.
    pub ephemeral: bool,
    validate: fn(&Value) -> Result<(), serde_json::Error>,
    pub(crate) register_ts: crate::types::RegisterTypeFn,
    #[cfg(test)]
    inspect: fn(&mut tests::TypeInspector) -> Result<(), tests::InspectError>,
}

impl fmt::Debug for EventSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventSpec")
            .field("channel", &self.channel)
            .finish()
    }
}

impl EventSpec {
    /// Validates `payload` against this event's Rust payload type.
    pub fn validate(&self, payload: &Value) -> Result<(), SchemaError> {
        (self.validate)(payload).map_err(|err| SchemaError {
            code: ErrorCode::InvalidPayload,
            message: format!("invalid payload for event '{}': {err}", self.channel),
        })
    }
}

/// Registered command channel and its argument and reply validators.
#[derive(Clone, Copy)]
pub struct CommandSpec {
    /// Exact command channel name.
    pub channel: &'static str,
    /// Whether the arguments hold a secret, so validation errors must not describe them.
    redact_errors: bool,
    validate_args: fn(&Value) -> Result<(), serde_json::Error>,
    validate_reply: fn(&Value) -> Result<(), serde_json::Error>,
    pub(crate) register_args_ts: crate::types::RegisterTypeFn,
    pub(crate) register_reply_ts: crate::types::RegisterTypeFn,
    #[cfg(test)]
    inspect_args: fn(&mut tests::TypeInspector) -> Result<(), tests::InspectError>,
    #[cfg(test)]
    inspect_reply: fn(&mut tests::TypeInspector) -> Result<(), tests::InspectError>,
}

impl fmt::Debug for CommandSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandSpec")
            .field("channel", &self.channel)
            .finish()
    }
}

impl CommandSpec {
    /// Validates `payload` against this command's request argument type.
    ///
    /// For a command that carries a secret the error says nothing about the payload: serde's
    /// messages quote the offending value (`invalid type: string "hunter2"`) and unknown field
    /// names, and the error travels back to the caller and into logs.
    pub fn validate_args(&self, payload: &Value) -> Result<(), SchemaError> {
        (self.validate_args)(payload).map_err(|err| SchemaError {
            code: ErrorCode::InvalidPayload,
            message: if self.redact_errors {
                format!(
                    "invalid payload for command '{}': arguments rejected, details withheld because they may hold a secret",
                    self.channel
                )
            } else {
                format!("invalid payload for command '{}': {err}", self.channel)
            },
        })
    }

    /// Validates `payload` against this command's reply type.
    pub fn validate_reply(&self, payload: &Value) -> Result<(), SchemaError> {
        (self.validate_reply)(payload).map_err(|err| SchemaError {
            code: ErrorCode::InvalidPayload,
            message: format!(
                "invalid reply payload for command '{}': {err}",
                self.channel
            ),
        })
    }
}

/// Registers a state channel and its Rust payload type. Each event replaces the last one.
pub const fn event<T>(channel: &'static str) -> EventSpec
where
    T: Serialize + DeserializeOwned + TS + 'static,
{
    EventSpec {
        channel,
        ephemeral: false,
        validate: deserialize_value::<T>,
        register_ts: crate::types::register_type::<T>,
        #[cfg(test)]
        inspect: tests::inspect_type::<T>,
    }
}

/// Registers a channel for things that happen, such as a notification arriving. Only clients
/// subscribed at that moment get the event.
pub const fn ephemeral<T>(channel: &'static str) -> EventSpec
where
    T: Serialize + DeserializeOwned + TS + 'static,
{
    EventSpec {
        ephemeral: true,
        ..event::<T>(channel)
    }
}

/// Registers a command channel alongside its request argument and reply types.
pub const fn command<Args, Reply>(channel: &'static str) -> CommandSpec
where
    Args: Serialize + DeserializeOwned + TS + 'static,
    Reply: Serialize + DeserializeOwned + TS + 'static,
{
    CommandSpec {
        channel,
        redact_errors: false,
        validate_args: deserialize_value::<Args>,
        validate_reply: deserialize_value::<Reply>,
        register_args_ts: crate::types::register_type::<Args>,
        register_reply_ts: crate::types::register_type::<Reply>,
        #[cfg(test)]
        inspect_args: tests::inspect_type::<Args>,
        #[cfg(test)]
        inspect_reply: tests::inspect_type::<Reply>,
    }
}

/// Registers a command whose arguments carry a secret, such as a password. Validation errors
/// for it never quote the payload.
pub const fn secret_command<Args, Reply>(channel: &'static str) -> CommandSpec
where
    Args: Serialize + DeserializeOwned + TS + 'static,
    Reply: Serialize + DeserializeOwned + TS + 'static,
{
    CommandSpec {
        redact_errors: true,
        validate_args: validate_secret::<Args>,
        ..command::<Args, Reply>(channel)
    }
}

fn deserialize_value<T>(value: &Value) -> Result<(), serde_json::Error>
where
    T: Serialize + DeserializeOwned,
{
    let typed = T::deserialize(value)?;
    reject_positional_structs(value, &serde_json::to_value(typed)?)
}

/// [`deserialize_value`] for arguments that hold a secret: wipes the copy it writes back. The
/// typed copy is the type's own business, see `AuthRespondArgs`.
fn validate_secret<T>(value: &Value) -> Result<(), serde_json::Error>
where
    T: Serialize + DeserializeOwned,
{
    let typed = T::deserialize(value)?;
    let mut canonical = serde_json::to_value(&typed)?;
    let result = reject_positional_structs(value, &canonical);
    crate::secret::wipe_value(&mut canonical);
    result
}

/// Rejects arrays sent in place of objects.
///
/// Serde also reads a struct from an array of its fields in order, but the bus forwards the
/// original JSON, so receivers would get a shape the schema doesn't describe. `canonical` is the
/// same payload written back by serde.
fn reject_positional_structs(value: &Value, canonical: &Value) -> Result<(), serde_json::Error> {
    match (value, canonical) {
        (Value::Object(fields), Value::Object(canonical)) => fields
            .iter()
            .filter_map(|(key, field)| Some((field, canonical.get(key)?)))
            .try_for_each(|(field, canonical)| reject_positional_structs(field, canonical)),
        (Value::Array(items), Value::Array(canonical)) => items
            .iter()
            .zip(canonical)
            .try_for_each(|(item, canonical)| reject_positional_structs(item, canonical)),
        (Value::Array(_), Value::Object(_)) => Err(serde::de::Error::custom(
            "invalid type: sequence, expected an object",
        )),
        // Serde also reads a unit enum variant from `{"variant": null}`.
        (Value::Object(_), Value::String(_)) => Err(serde::de::Error::custom(
            "invalid type: map, expected a string",
        )),
        _ => Ok(()),
    }
}

/// Iterates over all registered built-in event channels.
pub fn events() -> impl Iterator<Item = &'static EventSpec> {
    EVENT_GROUPS.iter().copied().flatten()
}

/// Iterates over all registered built-in command channels.
pub fn commands() -> impl Iterator<Item = &'static CommandSpec> {
    COMMAND_GROUPS.iter().copied().flatten()
}

/// Looks up the registered event specification for an exact channel name.
///
/// A `prefix.*` specification covers the names with one more snake_case segment after the prefix,
/// except names of registered commands.
pub fn find_event(channel: &str) -> Option<&'static EventSpec> {
    if channel.ends_with(".*") {
        return None;
    }
    events().find(|spec| spec.channel == channel).or_else(|| {
        events().find(|spec| covers(spec.channel, channel) && !is_command_channel(channel))
    })
}

/// Returns `true` if `channel` is a registered event channel whose events are not kept.
pub fn is_ephemeral(channel: &str) -> bool {
    find_event(channel).is_some_and(|spec| spec.ephemeral)
}

fn covers(pattern: &str, channel: &str) -> bool {
    pattern
        .strip_suffix('*')
        .and_then(|prefix| channel.strip_prefix(prefix))
        .is_some_and(is_shell_defined_segment)
}

/// One snake_case segment: starts with a-z, then a-z, 0-9 and single inner underscores.
pub(crate) fn is_shell_defined_segment(segment: &str) -> bool {
    segment.starts_with(|c: char| c.is_ascii_lowercase())
        && !segment.ends_with('_')
        && !segment.contains("__")
        && segment
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// Looks up a registered command specification by exact channel name.
pub fn find_command(channel: &str) -> Option<&'static CommandSpec> {
    commands().find(|spec| spec.channel == channel)
}

/// Returns `true` if `channel` is a registered built-in event channel.
pub fn is_event_channel(channel: &str) -> bool {
    find_event(channel).is_some()
}

/// Returns `true` if `channel` is a registered built-in command channel.
pub fn is_command_channel(channel: &str) -> bool {
    find_command(channel).is_some()
}

/// Returns `true` if `channel` is a command whose arguments hold a secret, such as a password.
/// They must not be logged, and are to be wiped after use.
pub fn is_secret_command(channel: &str) -> bool {
    find_command(channel).is_some_and(|spec| spec.redact_errors)
}

/// Returns `true` if `channel` is a registered built-in event or command channel.
pub fn is_known_channel(channel: &str) -> bool {
    is_event_channel(channel) || is_command_channel(channel)
}

/// Returns `true` if `pattern` matches at least one registered event channel.
///
/// Exact patterns must name a registered event channel; `.*` patterns must match
/// the dot-delimited prefix of at least one registered event channel.
pub fn is_known_subscription(pattern: &str) -> bool {
    if !channel::is_valid_subscription(pattern) {
        return false;
    }
    match pattern.strip_suffix(".*") {
        Some(prefix) => events().any(|spec| {
            spec.channel
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
        }),
        None => is_event_channel(pattern),
    }
}

/// Validates an event `payload` for `channel`.
pub fn validate_event(channel: &str, payload: &Value) -> Result<(), SchemaError> {
    if let Some(spec) = find_event(channel) {
        return spec.validate(payload);
    }
    let message = if is_command_channel(channel) {
        format!("channel '{channel}' is a command, not an event")
    } else {
        format!(
            "unknown event channel '{}'",
            channel::for_diagnostics(channel)
        )
    };
    Err(SchemaError {
        code: ErrorCode::UnknownChannel,
        message,
    })
}

/// Validates a command request `payload` for `channel`.
pub fn validate_command(channel: &str, payload: &Value) -> Result<(), SchemaError> {
    if let Some(spec) = find_command(channel) {
        return spec.validate_args(payload);
    }
    let message = if is_event_channel(channel) {
        format!("channel '{channel}' is an event, not a command")
    } else {
        format!("unknown command '{}'", channel::for_diagnostics(channel))
    };
    Err(SchemaError {
        code: ErrorCode::UnknownCommand,
        message,
    })
}

/// Validates a command reply `payload` for `channel`.
pub fn validate_reply(channel: &str, payload: &Value) -> Result<(), SchemaError> {
    if let Some(spec) = find_command(channel) {
        return spec.validate_reply(payload);
    }
    let message = if is_event_channel(channel) {
        format!("channel '{channel}' is an event, not a command")
    } else {
        format!("unknown command '{}'", channel::for_diagnostics(channel))
    };
    Err(SchemaError {
        code: ErrorCode::UnknownCommand,
        message,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fmt;

    use serde::de::{
        self, DeserializeOwned, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess,
        Visitor,
    };
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::{
        commands, covers, events, is_command_channel, is_event_channel, is_known_channel,
        is_known_subscription, validate_command, validate_event, validate_reply,
    };
    use crate::channel;
    use crate::envelope::{ErrorCode, ErrorPayload};

    #[test]
    fn patterns_cover_one_snake_case_segment() {
        for name in ["ui.drawer", "ui.drawer_2"] {
            assert!(covers("ui.*", name), "{name}");
        }
        for name in [
            "ui",
            "ui.",
            "ui.*",
            "ui.a.b",
            "ui.myKey",
            "ui.my-key",
            "ui._a",
            "ui.a_",
            "ui.a__b",
            "ui.2a",
            "uix.a",
        ] {
            assert!(!covers("ui.*", name), "{name}");
        }
        assert!(!covers("shell.monitors", "shell.monitors"));
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct InspectError(String);

    impl fmt::Display for InspectError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for InspectError {}

    impl de::Error for InspectError {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    #[derive(Default)]
    pub(super) struct TypeInspector {
        pub fields: Vec<(&'static str, &'static str)>,
        pub variants: Vec<(&'static str, &'static str)>,
        enum_choices: Vec<(usize, usize)>,
        enum_cursor: usize,
        depth: usize,
    }

    pub(super) fn inspect_type<T: DeserializeOwned>(
        out: &mut TypeInspector,
    ) -> Result<(), InspectError> {
        let mut pending_choices: Vec<Vec<(usize, usize)>> = vec![Vec::new()];
        let mut seen_plans: BTreeSet<Vec<(usize, usize)>> = BTreeSet::new();

        while let Some(plan) = pending_choices.pop() {
            if !seen_plans.insert(plan.clone()) {
                continue;
            }
            let mut pass = TypeInspector {
                fields: Vec::new(),
                variants: Vec::new(),
                enum_choices: plan.clone(),
                enum_cursor: 0,
                depth: 0,
            };
            let discovered = pass.run::<T>()?;
            out.fields.extend(pass.fields);
            out.variants.extend(pass.variants);

            for (enum_idx, count) in discovered {
                for choice in 1..count {
                    let mut next_plan = plan.clone();
                    if !next_plan.iter().any(|(idx, _)| *idx == enum_idx) {
                        next_plan.push((enum_idx, choice));
                        next_plan.sort_unstable();
                        pending_choices.push(next_plan);
                    }
                }
            }
        }

        Ok(())
    }

    struct PassInspector<'a> {
        root: &'a mut TypeInspector,
        discovered_enums: &'a mut Vec<(usize, usize)>,
    }

    impl TypeInspector {
        fn run<T: DeserializeOwned>(&mut self) -> Result<Vec<(usize, usize)>, InspectError> {
            let mut discovered = Vec::new();
            let mut pass = PassInspector {
                root: self,
                discovered_enums: &mut discovered,
            };
            let _ = T::deserialize(&mut pass)?;
            Ok(discovered)
        }

        fn choice_for(&self, enum_idx: usize) -> usize {
            self.enum_choices
                .iter()
                .find_map(|(idx, choice)| (*idx == enum_idx).then_some(*choice))
                .unwrap_or(0)
        }
    }

    struct StrDeserializer<'a>(&'a str);

    impl<'de> de::Deserializer<'de> for StrDeserializer<'de> {
        type Error = InspectError;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_borrowed_str(self.0)
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    struct CountSeq<'a, 'b> {
        pass: &'b mut PassInspector<'a>,
        remaining: usize,
    }

    impl<'de> SeqAccess<'de> for CountSeq<'_, '_> {
        type Error = InspectError;

        fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>
        where
            T: DeserializeSeed<'de>,
        {
            if self.remaining == 0 {
                return Ok(None);
            }
            self.remaining -= 1;
            self.pass.root.depth += 1;
            let res = seed.deserialize(&mut *self.pass);
            self.pass.root.depth -= 1;
            res.map(Some)
        }
    }

    struct StructFieldsMap<'a, 'b> {
        pass: &'b mut PassInspector<'a>,
        fields: &'static [&'static str],
        index: usize,
    }

    impl<'de> MapAccess<'de> for StructFieldsMap<'_, '_> {
        type Error = InspectError;

        fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
        where
            K: DeserializeSeed<'de>,
        {
            let Some(&field) = self.fields.get(self.index) else {
                return Ok(None);
            };
            seed.deserialize(StrDeserializer(field)).map(Some)
        }

        fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
        where
            V: DeserializeSeed<'de>,
        {
            self.index += 1;
            self.pass.root.depth += 1;
            let res = seed.deserialize(&mut *self.pass);
            self.pass.root.depth -= 1;
            res
        }
    }

    struct SampleMap<'a, 'b> {
        pass: &'b mut PassInspector<'a>,
        yielded: bool,
    }

    impl<'de> MapAccess<'de> for SampleMap<'_, '_> {
        type Error = InspectError;

        fn next_key_seed<K>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>
        where
            K: DeserializeSeed<'de>,
        {
            if self.yielded || self.pass.root.depth >= 16 {
                return Ok(None);
            }
            self.yielded = true;
            seed.deserialize(StrDeserializer("sample_key")).map(Some)
        }

        fn next_value_seed<V>(&mut self, seed: V) -> Result<V::Value, Self::Error>
        where
            V: DeserializeSeed<'de>,
        {
            self.pass.root.depth += 1;
            let res = seed.deserialize(&mut *self.pass);
            self.pass.root.depth -= 1;
            res
        }
    }

    struct EnumInspector<'a, 'b> {
        pass: &'b mut PassInspector<'a>,
        type_name: &'static str,
        variant: &'static str,
    }

    impl<'de> EnumAccess<'de> for EnumInspector<'_, '_> {
        type Error = InspectError;
        type Variant = Self;

        fn variant_seed<V>(self, seed: V) -> Result<(V::Value, Self::Variant), Self::Error>
        where
            V: DeserializeSeed<'de>,
        {
            let val = seed.deserialize(StrDeserializer(self.variant))?;
            Ok((val, self))
        }
    }

    impl<'de> VariantAccess<'de> for EnumInspector<'_, '_> {
        type Error = InspectError;

        fn unit_variant(self) -> Result<(), Self::Error> {
            Ok(())
        }

        fn newtype_variant_seed<T>(self, seed: T) -> Result<T::Value, Self::Error>
        where
            T: DeserializeSeed<'de>,
        {
            self.pass.root.depth += 1;
            let res = seed.deserialize(&mut *self.pass);
            self.pass.root.depth -= 1;
            res
        }

        fn tuple_variant<V>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>,
        {
            visitor.visit_seq(CountSeq {
                pass: self.pass,
                remaining: len,
            })
        }

        fn struct_variant<V>(
            self,
            fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>,
        {
            for &field in fields {
                self.pass.root.fields.push((self.type_name, field));
            }
            visitor.visit_map(StructFieldsMap {
                pass: self.pass,
                fields,
                index: 0,
            })
        }
    }

    impl<'de> de::Deserializer<'de> for &mut PassInspector<'_> {
        type Error = InspectError;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            // A bool, so that untagged enums have a variant to land on.
            visitor.visit_bool(false)
        }

        fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_bool(false)
        }

        fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_i8(0)
        }

        fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_i16(0)
        }

        fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_i32(0)
        }

        fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_i64(0)
        }

        fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_i128(0)
        }

        fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u8(0)
        }

        fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u16(0)
        }

        fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u32(0)
        }

        fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u64(0)
        }

        fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u128(0)
        }

        fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_f32(0.0)
        }

        fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_f64(0.0)
        }

        fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_char('a')
        }

        fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_borrowed_str("a")
        }

        fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_string(String::from("a"))
        }

        fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_borrowed_bytes(b"")
        }

        fn deserialize_byte_buf<V: Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_byte_buf(Vec::new())
        }

        fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            if self.root.depth >= 16 {
                visitor.visit_none()
            } else {
                self.root.depth += 1;
                let res = visitor.visit_some(&mut *self);
                self.root.depth -= 1;
                res
            }
        }

        fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_unit()
        }

        fn deserialize_unit_struct<V: Visitor<'de>>(
            self,
            _name: &'static str,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_unit()
        }

        fn deserialize_newtype_struct<V: Visitor<'de>>(
            self,
            _name: &'static str,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_newtype_struct(self)
        }

        fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            let remaining = usize::from(self.root.depth < 16);
            visitor.visit_seq(CountSeq {
                pass: self,
                remaining,
            })
        }

        fn deserialize_tuple<V: Visitor<'de>>(
            self,
            len: usize,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(CountSeq {
                pass: self,
                remaining: len,
            })
        }

        fn deserialize_tuple_struct<V: Visitor<'de>>(
            self,
            _name: &'static str,
            len: usize,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(CountSeq {
                pass: self,
                remaining: len,
            })
        }

        fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_map(SampleMap {
                pass: self,
                yielded: false,
            })
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            name: &'static str,
            fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            for &field in fields {
                self.root.fields.push((name, field));
            }
            visitor.visit_map(StructFieldsMap {
                pass: self,
                fields,
                index: 0,
            })
        }

        fn deserialize_enum<V: Visitor<'de>>(
            self,
            name: &'static str,
            variants: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            for &variant in variants {
                self.root.variants.push((name, variant));
            }
            let enum_idx = self.root.enum_cursor;
            self.root.enum_cursor += 1;
            self.discovered_enums.push((enum_idx, variants.len()));

            let choice = self.root.choice_for(enum_idx);
            let variant = variants
                .get(choice)
                .copied()
                .ok_or_else(|| InspectError(format!("enum '{name}' has no variants")))?;
            visitor.visit_enum(EnumInspector {
                pass: self,
                type_name: name,
                variant,
            })
        }

        fn deserialize_identifier<V: Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_borrowed_str("a")
        }

        fn deserialize_ignored_any<V: Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_unit()
        }
    }

    fn is_snake_case(ident: &str) -> bool {
        let bytes = ident.as_bytes();
        let Some(&first) = bytes.first() else {
            return false;
        };
        let Some(&last) = bytes.last() else {
            return false;
        };
        if !first.is_ascii_lowercase() || !(last.is_ascii_lowercase() || last.is_ascii_digit()) {
            return false;
        }
        if ident.contains("__") {
            return false;
        }
        bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    }

    fn check_registered_type(
        channel: &str,
        role: &str,
        inspect_fn: fn(&mut TypeInspector) -> Result<(), InspectError>,
    ) {
        let mut inspector = TypeInspector::default();
        inspect_fn(&mut inspector)
            .unwrap_or_else(|err| panic!("failed to inspect {role} type for '{channel}': {err}"));

        for (type_name, field) in inspector.fields {
            assert!(
                is_snake_case(field),
                "channel '{channel}' ({role}) has non-snake_case field '{type_name}.{field}'"
            );
        }
        for (type_name, variant) in inspector.variants {
            assert!(
                is_snake_case(variant),
                "channel '{channel}' ({role}) has non-snake_case variant '{type_name}::{variant}'"
            );
        }
    }

    #[test]
    fn all_registered_channels_fields_and_variants_are_snake_case() {
        let mut seen = BTreeSet::new();

        for spec in events() {
            let name = spec.channel.strip_suffix(".*").unwrap_or(spec.channel);
            assert!(
                channel::is_valid_channel(name),
                "invalid event channel name '{}'",
                spec.channel
            );
            assert!(
                name.split('.').all(is_snake_case),
                "event channel '{}' segments must be snake_case",
                spec.channel
            );
            assert!(
                seen.insert(spec.channel),
                "duplicate channel registration '{}'",
                spec.channel
            );
            check_registered_type(spec.channel, "event payload", spec.inspect);
        }

        for spec in commands() {
            assert!(
                channel::is_valid_channel(spec.channel),
                "invalid command channel name '{}'",
                spec.channel
            );
            assert!(
                spec.channel.split('.').all(is_snake_case),
                "command channel '{}' segments must be snake_case",
                spec.channel
            );
            assert!(
                seen.insert(spec.channel),
                "duplicate channel registration '{}'",
                spec.channel
            );
            check_registered_type(spec.channel, "command args", spec.inspect_args);
            check_registered_type(spec.channel, "command reply", spec.inspect_reply);
        }
    }

    #[test]
    fn snake_case_inspector_catches_camel_case_in_nested_fields_and_enums() {
        #[derive(Serialize, Deserialize)]
        #[allow(non_snake_case)]
        struct BadInner {
            camelCaseField: u32,
        }

        #[derive(Serialize, Deserialize)]
        enum BadEnum {
            #[serde(rename = "good_one")]
            GoodOne,
            NotSnake,
        }

        #[derive(Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[allow(non_snake_case)]
        enum BadVariantStruct {
            OkUnit,
            WithData { badNestedField: String },
        }

        #[derive(Serialize, Deserialize)]
        struct Outer {
            items: Option<Vec<BadInner>>,
            mode: BadEnum,
        }

        let mut inspector = TypeInspector::default();
        inspect_type::<Outer>(&mut inspector).unwrap();
        assert!(
            inspector
                .fields
                .iter()
                .any(|(_, field)| *field == "camelCaseField" && !is_snake_case(field))
        );
        assert!(
            inspector
                .variants
                .iter()
                .any(|(_, variant)| *variant == "NotSnake" && !is_snake_case(variant))
        );

        let mut variant_inspector = TypeInspector::default();
        inspect_type::<BadVariantStruct>(&mut variant_inspector).unwrap();
        assert!(
            variant_inspector
                .fields
                .iter()
                .any(|(_, field)| *field == "badNestedField" && !is_snake_case(field))
        );
    }

    #[test]
    fn channel_lookup_and_unknown_channel_errors_use_envelope_error_codes() {
        assert!(is_event_channel("shell.monitors"));
        assert!(!is_command_channel("shell.monitors"));
        assert!(is_command_channel("shell.surface.set_visible"));
        assert!(!is_event_channel("shell.surface.set_visible"));
        assert!(is_known_channel("shell.monitors"));
        assert!(is_known_channel("shell.surface.set_visible"));
        assert!(is_event_channel("shell.popup"));
        assert!(is_command_channel("shell.popup.open"));
        assert!(!is_known_channel("shell.popup.move"));
        assert!(!is_known_channel("ui.no-such.name"));

        assert!(is_known_subscription("shell.monitors"));
        assert!(is_known_subscription("shell.*"));
        assert!(is_known_subscription("config.*"));
        assert!(!is_known_subscription("shel.*"));
        assert!(!is_known_subscription("shell.surface.*"));
        assert!(!is_known_subscription("shell.popup.*"));
        assert!(!is_known_subscription("unknown.*"));

        let err = validate_event("unknown.topic", &json!({})).unwrap_err();
        assert_eq!(err.code, ErrorCode::UnknownChannel);
        assert!(err.message.contains("unknown.topic"));
        let wire: ErrorPayload = err.into();
        assert_eq!(wire.code, ErrorCode::UnknownChannel);

        let wrong_kind_event = validate_event("shell.surface.set_visible", &json!({})).unwrap_err();
        assert_eq!(wrong_kind_event.code, ErrorCode::UnknownChannel);
        assert!(wrong_kind_event.message.contains("command"));

        let cmd_err = validate_command("unknown.cmd", &json!({})).unwrap_err();
        assert_eq!(cmd_err.code, ErrorCode::UnknownCommand);
        assert!(cmd_err.message.contains("unknown.cmd"));

        let wrong_kind_cmd = validate_command("shell.monitors", &json!({})).unwrap_err();
        assert_eq!(wrong_kind_cmd.code, ErrorCode::UnknownCommand);
        assert!(wrong_kind_cmd.message.contains("event"));

        let reply_err = validate_reply("unknown.cmd", &json!({"ok": true})).unwrap_err();
        assert_eq!(reply_err.code, ErrorCode::UnknownCommand);
    }

    #[test]
    fn only_things_that_happen_are_ephemeral() {
        let mut names: Vec<&str> = events()
            .filter(|spec| spec.ephemeral)
            .map(|spec| spec.channel)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "auth.prompt",
                "auth.result",
                "bus.dropped",
                "dev.changed",
                "fs.changed",
                "image.ready",
                "notifications.closed",
                "notifications.posted",
                "polkit.completed",
                "polkit.error",
                "polkit.info",
                "polkit.prompt",
                "polkit.request",
                "screen.capture_failed",
                "screen.captured"
            ]
        );
        assert!(!super::is_ephemeral("ui.drawer"));
        assert!(!super::is_ephemeral("no.such"));
    }
}
