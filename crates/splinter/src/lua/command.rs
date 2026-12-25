//! `command(channel, args)`: sends a command and waits on the Lua thread for the reply (D-07).
//! Spec: `docs/sdk.md` → Lua.
//!
//! A script waits for one command at a time, so the main thread's side ([`Commander`]) keeps one
//! broker client for all of them. When the script stopped waiting, that client is disconnected:
//! the broker then forgets the request and drops a reply that comes later.
//!
//! # Reload
//!
//! A reload needs the Lua thread, which may be waiting for a command. Commands are cut short while
//! one is on its way: they raise at once, so the reload waits for running code only. For the same
//! reason a script can't send `shell.reload` itself; it would wait for its own end.

use std::sync::mpsc;
use std::time::Duration;

use mlua::Lua;
use serde_json::Value;
use splinter_ipc::broker::{Broker, ClientId, Outbound};
use splinter_ipc::channel;
use splinter_ipc::envelope::{Envelope, ErrorPayload, MessageType};
use splinter_ipc::schema;

use super::bus::{Context, Kind, Phase, Unanswered, check_root, split, text};
use super::convert::{ToJson, from_json};

/// How long a script waits for a reply, like the SDK.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// What a script hears back: the reply, or why there is none.
pub type Reply = Result<Value, String>;

/// Checks that a script may send this. The broker has no rules per client, so these are Lua's own.
fn check(channel: &str) -> Result<(), String> {
    if !channel::is_valid_channel(channel) {
        // Not repeated: arguments in the wrong order could put anything here.
        return Err("this is not a valid channel name".to_owned());
    }
    check_root(channel)?;
    if schema::is_secret_command(channel) {
        return Err(format!(
            "`{channel}` takes a secret and is not available in Lua"
        ));
    }
    match channel {
        // It never unlocks anyway. The lock acts on a proof from PAM, not on the bus.
        "session.unlock" => Err("`session.unlock` is not available in Lua".to_owned()),
        "shell.reload" => Err(
            "`shell.reload` is not available in Lua: the reload has to wait for this script, and \
             this script would wait for the reload"
                .to_owned(),
        ),
        _ => Ok(()),
    }
}

/// The arguments as the command wants them. Lua's `{}` is an empty table, unless the command
/// takes only a list there.
fn arguments(channel: &str, args: &mlua::Value) -> Result<Value, String> {
    if args.is_nil() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let tables = ToJson::ARGUMENTS.value(args)?;
    if !schema::is_command_channel(channel) || schema::validate_command(channel, &tables).is_ok() {
        return Ok(tables);
    }
    let lists = ToJson::ARGUMENTS_WITH_LISTS.value(args)?;
    if schema::validate_command(channel, &lists).is_ok() {
        return Ok(lists);
    }
    Ok(tables)
}

fn send(
    context: &Context,
    lua: &Lua,
    channel: &str,
    args: &mlua::Value,
) -> Result<mlua::Value, String> {
    if context.phase.get() == Phase::Config {
        return Err(
            "commands work only in callbacks (see `subscribe`), not while the file runs for its \
             config"
                .to_owned(),
        );
    }
    check(channel)?;
    let args = arguments(channel, args)?;
    let shown = channel::for_diagnostics(channel);
    let asked = context.ask(COMMAND_TIMEOUT, |reply| Kind::Command {
        channel: channel.to_owned(),
        args,
        reply,
    });
    match asked {
        Ok(Ok(reply)) => from_json(lua, &reply),
        Ok(Err(message)) => Err(format!("`{shown}`: {message}")),
        Err(Unanswered::Late) => Err(format!("`{shown}`: no reply within {COMMAND_TIMEOUT:?}")),
        Err(Unanswered::Gone) => Err(format!("`{shown}`: the shell stopped waiting for it")),
    }
}

/// Adds the native half of `command` and the value `null`. See `bus::install`.
pub fn install(lua: &Lua, context: &std::rc::Rc<Context>) -> mlua::Result<()> {
    let globals = lua.globals();
    globals.set("null", mlua::Value::NULL)?;
    let bus = context.clone();
    globals.set(
        "__command",
        lua.create_function(
            move |lua, (channel, args): (mlua::LuaString, mlua::Value)| {
                let result = text(&channel).and_then(|channel| send(&bus, lua, &channel, &args));
                Ok(split(result))
            },
        )?,
    )
}

/// The main thread's side.
#[derive(Default)]
pub struct Commander {
    client: Option<ClientId>,
    waiting: Option<mpsc::Sender<Reply>>,
    /// A reload is on its way to the Lua thread or running there.
    reloading: bool,
}

impl Commander {
    /// Hands a command to the broker. Never waits: the reply comes through
    /// [`deliver`](Self::deliver), in this turn or a later one.
    pub fn send(
        &mut self,
        broker: &mut Broker,
        channel: String,
        args: Value,
        reply: mpsc::Sender<Reply>,
    ) {
        if self.reloading {
            let _ = reply.send(Err("a config reload began, so it was not sent".to_owned()));
            return;
        }
        if self.waiting.take().is_some() {
            // The script stopped waiting for the one before.
            self.disconnect(broker);
        }
        let client = *self.client.get_or_insert_with(|| broker.connect());
        let mut envelope = Envelope::new(MessageType::Command);
        envelope.id = Some("lua".to_owned());
        envelope.channel = Some(channel);
        envelope.payload = args;
        match broker.handle(client, envelope) {
            Ok(()) => self.waiting = Some(reply),
            Err(err) => {
                let _ = reply.send(Err(err.message));
            }
        }
    }

    /// Gives the script the reply. Returns `false` if `outbound` is for somebody else.
    pub fn deliver(&mut self, outbound: &Outbound) -> bool {
        if self.client != Some(outbound.client) {
            return false;
        }
        let Some(waiting) = self.waiting.take() else {
            return true;
        };
        let payload = &outbound.envelope.payload;
        let _ = waiting.send(match outbound.envelope.kind {
            MessageType::Error => Err(serde_json::from_value::<ErrorPayload>(payload.clone())
                .map_or_else(|_| "it failed".to_owned(), |err| err.message)),
            _ => Ok(payload.clone()),
        });
        true
    }

    /// A reload began: whoever waits hears so now, and nobody can wait until it is over.
    pub fn interrupt(&mut self) {
        self.reloading = true;
        if let Some(waiting) = &self.waiting {
            let _ = waiting.send(Err(
                "a config reload began, so its reply was not waited for".to_owned(),
            ));
        }
    }

    pub fn reload_ended(&mut self) {
        self.reloading = false;
    }

    /// Whoever waits hears that no reply comes. Returns the client to disconnect.
    pub fn reset(&mut self) -> Option<ClientId> {
        self.waiting = None;
        self.client.take()
    }

    fn disconnect(&mut self, broker: &mut Broker) {
        if let Some(client) = self.client.take() {
            broker.disconnect(client);
        }
    }
}

#[cfg(test)]
mod tests;
