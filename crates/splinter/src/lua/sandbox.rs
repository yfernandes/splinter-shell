//! One Lua VM as a script may see it: a trimmed standard library, a memory limit and a time limit.
//!
//! The VM belongs to the Lua thread. Nothing here is `Send`, which is the point: a VM can't be
//! handed to another thread by mistake.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{HookTriggers, Lua, LuaOptions, StdLib, VmState};

use super::{bus, command};
use crate::config::paths::LuaLayer;

/// What one VM may allocate, in bytes. A config script is a few kilobytes of tables. This is the
/// most a runaway `string.rep` or table loop can take before it fails with "not enough memory".
pub const MEMORY_LIMIT: usize = 64 << 20;

/// How many VM instructions pass between two looks at the clock, about 50 µs of script.
const CHECK_EVERY: u32 = 10_000;

/// Written in Lua so that it shares the VM's own function values and can't be told apart from
/// the real thing. Runs once, before the script, and keeps what it needs as upvalues.
const PRELUDE: &str = r##"
local rawload, rawsetmetatable, rawget, type, select, error =
    load, setmetatable, rawget, type, select, error
local rawrep, rawpcall, pack, unpack = string.rep, pcall, table.pack, table.unpack

-- No files by name and no precompiled code: text from the script itself, nothing else. `load`
-- keeps its environment argument.
dofile = nil
loadfile = nil
load = function(chunk, ...)
  if select("#", ...) >= 3 then
    local name, _, env = ...
    return rawload(chunk, name, "t", env)
  end
  return rawload(chunk, (...), "t")
end

-- A finalizer runs with the instruction hook off, so one that never returns couldn't be
-- stopped. Metatables are the only way to give a table one.
setmetatable = function(value, metatable)
  if type(metatable) == "table" and rawget(metatable, "__gc") ~= nil then
    error("__gc is not available in shell.lua", 2)
  end
  return rawsetmetatable(value, metatable)
end

-- An error raised by the time limit calls the message handler of the nearest `xpcall` before it
-- unwinds, and Lua keeps hooks off until the unwinding is over: a handler that never returns
-- couldn't be stopped. Here the handler runs after the unwinding, under the hook like any code.
-- It no longer sees the stack that raised the error, which only a `debug` library could use.
xpcall = function(f, handler, ...)
  if type(handler) ~= "function" then
    error("bad argument #2 to 'xpcall' (function expected)", 2)
  end
  local results = pack(rawpcall(f, ...))
  if results[1] then
    return unpack(results, 1, results.n)
  end
  local _, handled = rawpcall(handler, results[2])
  return false, handled
end

-- `config` and `toml` are native; see `config::install`. These put the script's file and line in
-- front of what they report and raise it as a plain string.
local rawconfig, rawtoml = __config, __toml
__config, __toml = nil, nil
config = function(table)
  if type(table) ~= "table" then
    error("bad argument #1 to 'config' (table expected, got " .. type(table) .. ")", 2)
  end
  rawconfig(table)
end
toml = function(path)
  if type(path) ~= "string" then
    error("bad argument #1 to 'toml' (string expected, got " .. type(path) .. ")", 2)
  end
  local value, message = rawtoml(path)
  if message then
    error(message, 2)
  end
  return value
end

-- The bus, native as well; see `bus::install`.
local rawget_state, rawsubscribe = __get, __subscribe
__get, __subscribe = nil, nil
state = {
  get = function(channel)
    if type(channel) ~= "string" then
      error("bad argument #1 to 'state.get' (string expected, got " .. type(channel) .. ")", 2)
    end
    local value, message = rawget_state(channel)
    if message then
      error("state.get: " .. message, 2)
    end
    return value
  end,
}
subscribe = function(channel, callback)
  if type(channel) ~= "string" then
    error("bad argument #1 to 'subscribe' (string expected, got " .. type(channel) .. ")", 2)
  end
  if type(callback) ~= "function" then
    error("bad argument #2 to 'subscribe' (function expected, got " .. type(callback) .. ")", 2)
  end
  local message = rawsubscribe(channel, callback)
  if message then
    error("subscribe: " .. message, 2)
  end
end

local rawcommand = __command
__command = nil
command = function(channel, args)
  if type(channel) ~= "string" then
    error("bad argument #1 to 'command' (string expected, got " .. type(channel) .. ")", 2)
  end
  local reply, message = rawcommand(channel, args)
  if message then
    error("command: " .. message, 2)
  end
  return reply
end

-- Repeating nothing a billion times copies zero bytes a billion times, inside one C call.
string.rep = function(s, n, sep)
  if s == "" and (sep == nil or sep == "") then
    return ""
  end
  return rawrep(s, n, sep)
end
"##;

/// Why a script didn't produce a result.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// It ran past its deadline and was stopped.
    TimedOut,
    /// An error, with the file name and line when Lua knew them.
    Error(String),
}

/// When the running script has to be done. Shared with the native functions that wait for the main
/// thread, because waiting isn't running.
pub struct Clock {
    deadline: Cell<Instant>,
    /// How much waiting may still move the deadline.
    allowance: Cell<Duration>,
}

impl Clock {
    fn new() -> Self {
        Self {
            deadline: Cell::new(Instant::now()),
            allowance: Cell::default(),
        }
    }

    /// The script was waiting for this long.
    pub fn pause(&self, waited: Duration) {
        let given = waited.min(self.allowance.get());
        self.allowance.set(self.allowance.get() - given);
        self.deadline.set(self.deadline.get() + given);
    }

    /// How long the script may still run.
    pub fn left(&self) -> Duration {
        self.deadline
            .get()
            .saturating_duration_since(Instant::now())
    }
}

/// A VM. It belongs to the file it was made for; what that file subscribes to lives in it.
pub struct Vm {
    pub lua: Lua,
    pub(super) bus: Rc<bus::Context>,
    clock: Rc<Clock>,
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.bus.clear();
    }
}

impl Vm {
    /// An empty, sandboxed VM. No `os`, `io`, `package`, `require`, `debug` or files: the library
    /// is `base` (without `dofile` and `loadfile`, and with a `load` for text only), `coroutine`,
    /// `table`, `string`, `utf8` and `math`.
    pub fn new(layer: &LuaLayer, port: &bus::Port) -> Result<Self, String> {
        let libs = StdLib::COROUTINE | StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH;
        let lua = Lua::new_with(libs, LuaOptions::default()).map_err(|e| e.to_string())?;
        lua.set_memory_limit(MEMORY_LIMIT)
            .map_err(|e| e.to_string())?;
        let name = layer.path.display().to_string();
        // `warn` would write to stderr, outside the log.
        lua.set_warning_function(move |_, message, _| {
            tracing::warn!(target: "lua", "{name}: {message}");
            Ok(())
        });
        super::config::install(&lua, layer).map_err(|e| e.to_string())?;
        let clock = Rc::new(Clock::new());
        let bus = Rc::new(bus::Context::new(&layer.path, port.clone(), clock.clone()));
        bus::install(&lua, &bus).map_err(|e| e.to_string())?;
        command::install(&lua, &bus).map_err(|e| e.to_string())?;
        lua.load(PRELUDE)
            .set_name("=sandbox")
            .exec()
            .map_err(|e| e.to_string())?;
        Ok(Self { lua, bus, clock })
    }

    /// Runs `f` and stops whatever Lua code it starts once `deadline` has passed.
    ///
    /// The hook looks at the clock every [`CHECK_EVERY`] instructions. Past the deadline it raises
    /// an error, and from then on at every instruction: a script can catch an error with `pcall`,
    /// but not one raised in every instruction that follows. It can't stop what no instruction
    /// runs: a long C function (`string.find` with a pathological pattern) finishes first.
    pub fn with_deadline<R>(
        &self,
        deadline: Instant,
        f: impl FnOnce(&Lua) -> mlua::Result<R>,
    ) -> Result<R, Failure> {
        self.clock.allowance.set(Duration::ZERO);
        self.limited(deadline, f)
    }

    /// Like [`with_deadline`](Self::with_deadline), for a script that may also wait for the main
    /// thread: up to `waiting` of that comes on top of `budget`.
    pub fn with_budget<R>(
        &self,
        budget: Duration,
        waiting: Duration,
        f: impl FnOnce(&Lua) -> mlua::Result<R>,
    ) -> Result<R, Failure> {
        self.clock.allowance.set(waiting);
        self.limited(Instant::now() + budget, f)
    }

    fn limited<R>(
        &self,
        deadline: Instant,
        f: impl FnOnce(&Lua) -> mlua::Result<R>,
    ) -> Result<R, Failure> {
        self.clock.deadline.set(deadline);
        let clock = self.clock.clone();
        let expired = Rc::new(Cell::new(false));
        let flag = expired.clone();
        let hooked = self.lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(CHECK_EVERY),
            move |lua, _| {
                if Instant::now() < clock.deadline.get() {
                    return Ok(VmState::Continue);
                }
                if !flag.replace(true) {
                    lua.set_global_hook(HookTriggers::new().every_nth_instruction(1), |_, _| {
                        Err(mlua::Error::runtime("time limit exceeded"))
                    })?;
                }
                Err(mlua::Error::runtime("time limit exceeded"))
            },
        );
        if let Err(err) = hooked {
            return Err(Failure::Error(describe(&err)));
        }
        let result = f(&self.lua);
        self.lua.remove_global_hook();
        self.lua.remove_hook();
        match result {
            _ if expired.get() => Err(Failure::TimedOut),
            Ok(value) => Ok(value),
            Err(err) => Err(Failure::Error(describe(&err))),
        }
    }
}

/// The message of an error without the Rust traceback that mlua adds around callbacks.
pub fn describe(err: &mlua::Error) -> String {
    match err {
        mlua::Error::CallbackError { cause, .. } => describe(cause),
        // mlua appends a Rust-side traceback to errors of `pcall`ed chunks; the line is enough.
        mlua::Error::RuntimeError(message) | mlua::Error::SyntaxError { message, .. } => message
            .split_once("\nstack traceback:")
            .map_or(message.as_str(), |(first, _)| first)
            .to_owned(),
        mlua::Error::MemoryError(_) => "not enough memory (the limit is 64 MiB)".to_owned(),
        other => other.to_string(),
    }
}
