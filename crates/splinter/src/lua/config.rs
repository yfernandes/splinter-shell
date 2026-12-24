//! What a script gives the config: the globals `config()` and `toml()`, and the conversion of the
//! Lua table it hands over into the same [`PartialConfig`] that a TOML file becomes.
//!
//! The conversion is written by hand instead of through serde, because serde would flatten what
//! the config has to tell apart: a field the script never mentioned (absent, so the layer below
//! keeps its value) from one it set to `false` or `0`.

use std::cell::RefCell;
use std::path::PathBuf;

use mlua::{Lua, Table, Value, Variadic};
use serde_json::{Map, Number};

use crate::config::PartialConfig;
use crate::config::load::{LoadError, load_toml_fragment, parse_lua_layer};
use crate::config::paths::LuaLayer;

/// Deepest nesting of a config table. Real configs have four levels or so.
const MAX_DEPTH: usize = 32;

/// The most values one conversion visits. A table can contain the same table twice, so the size
/// of what it expands to can be far beyond the size of the script that built it.
const MAX_NODES: usize = 200_000;

/// Where `toml()` resolves relative paths, and what `config()` was last given.
struct Context {
    base_dir: PathBuf,
    given: RefCell<Option<Handed>>,
}

struct Handed {
    table: Table,
    /// The line of the `config()` call, for errors in what it was given.
    line: Option<usize>,
}

/// Adds `config`, `toml` and `print` to the globals of `lua`.
pub fn install(lua: &Lua, layer: &LuaLayer) -> mlua::Result<()> {
    let base_dir = layer.path.parent().map(PathBuf::from).unwrap_or_default();
    lua.set_app_data(Context {
        base_dir,
        given: RefCell::new(None),
    });
    let globals = lua.globals();

    // The sandbox prelude wraps these two (`PRELUDE`): a Rust error would reach a script's `pcall`
    // as a userdata, so they report failure as a message instead and Lua raises it as a string.
    globals.set(
        "__config",
        lua.create_function(|lua, table: Table| {
            // Level 2: the script's line, past the Lua wrapper.
            let line = lua.inspect_stack(2, |frame| frame.current_line()).flatten();
            if let Some(context) = lua.app_data_ref::<Context>() {
                // The last call wins. The table is read when the script ends, so it may still
                // change after the call.
                *context.given.borrow_mut() = Some(Handed { table, line });
            }
            Ok(())
        })?,
    )?;

    globals.set(
        "__toml",
        lua.create_function(|lua, path: String| {
            let full = match lua.app_data_ref::<Context>() {
                Some(context) => context.base_dir.join(path),
                None => PathBuf::from(path),
            };
            let loaded = load_toml_fragment(&full)
                .map_err(|err| err.to_string())
                .and_then(|value| from_json(lua, &value, 0));
            Ok(match loaded {
                Ok(value) => (value, None),
                Err(message) => (Value::Nil, Some(message)),
            })
        })?,
    )?;

    let name = layer.path.display().to_string();
    globals.set(
        "print",
        lua.create_function(move |_, args: Variadic<Value>| {
            let parts = args
                .iter()
                .map(Value::to_string)
                .collect::<mlua::Result<Vec<_>>>()?;
            tracing::info!(target: "lua", "{name}: {}", parts.join("\t"));
            Ok(())
        })?,
    )?;
    Ok(())
}

/// What a finished script gave the config.
pub struct Produced {
    pub value: serde_json::Value,
    pub line: Option<usize>,
}

/// The config the script produced by returning a table or by `config()`. Neither is fine and
/// gives an empty layer: a script that only subscribes to events has no config to give. Both is an
/// error, since one of the two would be dropped without a word.
pub fn collect(lua: &Lua, returned: &Value) -> Result<Produced, ConvertError> {
    let given = lua
        .app_data_ref::<Context>()
        .and_then(|context| context.given.borrow_mut().take());
    let (table, line) = match (returned, given) {
        (Value::Table(_), Some(_)) => {
            return Err(ConvertError {
                message: "the script both returns a table and calls config(); use one of them"
                    .into(),
                line: None,
            });
        }
        (Value::Table(table), None) => (table.clone(), None),
        (Value::Nil, Some(Handed { table, line })) => (table, line),
        (Value::Nil, None) => {
            return Ok(Produced {
                value: serde_json::Value::Object(Map::new()),
                line: None,
            });
        }
        (other, _) => {
            return Err(ConvertError {
                message: format!(
                    "the script returned {} {}: return a table, or nothing and call config()",
                    article(other.type_name()),
                    other.type_name()
                ),
                line: None,
            });
        }
    };
    let mut walk = Walk::default();
    let value = walk
        .table(&table, 0)
        .map_err(|message| ConvertError { message, line })?;
    Ok(Produced { value, line })
}

fn article(noun: &str) -> &'static str {
    if noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// Why the script's config can't be used, and the line of its `config()` call if there was one.
#[derive(Debug)]
pub struct ConvertError {
    pub message: String,
    pub line: Option<usize>,
}

/// Turns the script's config into a layer, with the same validation as `config.toml`.
pub fn into_layer(given: Produced, layer: &LuaLayer) -> Result<PartialConfig, LoadError> {
    parse_lua_layer(given.value, layer, given.line)
}

/// Converts a table, remembering where it is so that an error can say which key.
#[derive(Default)]
struct Walk {
    path: Vec<String>,
    nodes: usize,
    /// The tables on the way down; meeting one of them again is a cycle.
    open: Vec<*const std::ffi::c_void>,
}

impl Walk {
    fn error(&self, what: &str) -> String {
        if self.path.is_empty() {
            what.to_owned()
        } else {
            format!("{}: {what}", self.path.join("."))
        }
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<serde_json::Value, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(self.error("the config is too large (more than 200000 values)"));
        }
        Ok(match value {
            Value::Boolean(flag) => serde_json::Value::Bool(*flag),
            Value::Integer(int) => serde_json::Value::Number(Number::from(*int)),
            Value::Number(float) => self.float(*float)?,
            Value::String(text) => match text.to_str() {
                Ok(text) => serde_json::Value::String(text.to_string()),
                Err(_) => return Err(self.error("the string is not valid UTF-8")),
            },
            Value::Table(table) => self.table(table, depth)?,
            // A `nil` in a table is absent and never gets here; a function, a coroutine or a
            // userdata has no config form.
            other => {
                return Err(self.error(&format!(
                    "{} values can't be part of the config",
                    other.type_name()
                )));
            }
        })
    }

    /// 60.0 is 60: Lua's `/` always returns a float, and `height = 120 / 2` shouldn't be an error.
    fn float(&self, float: f64) -> Result<serde_json::Value, String> {
        if !float.is_finite() {
            return Err(self.error("inf and nan are not supported"));
        }
        const EXACT: f64 = 9_007_199_254_740_992.0; // 2^53
        if float.fract() == 0.0 && float.abs() < EXACT {
            // Exact: it is integral and inside what an f64 holds without rounding.
            #[allow(clippy::cast_possible_truncation)]
            return Ok(serde_json::Value::Number(Number::from(float as i64)));
        }
        Number::from_f64(float)
            .map(serde_json::Value::Number)
            .ok_or_else(|| self.error("inf and nan are not supported"))
    }

    fn table(&mut self, table: &Table, depth: usize) -> Result<serde_json::Value, String> {
        if depth >= MAX_DEPTH {
            return Err(self.error("the tables are nested too deeply"));
        }
        let pointer = table.to_pointer();
        if self.open.contains(&pointer) {
            return Err(self.error("the table contains itself"));
        }
        if table.metatable().is_some() {
            // Its `__index` would give fields that a raw read doesn't see.
            return Err(self.error("the table has a metatable; give config a plain table"));
        }
        self.open.push(pointer);
        let mut entries = Vec::new();
        for pair in table.pairs::<Value, Value>() {
            entries.push(pair.map_err(|err| self.error(&err.to_string()))?);
        }
        let converted = self.entries(entries, depth);
        self.open.pop();
        converted
    }

    fn entries(
        &mut self,
        entries: Vec<(Value, Value)>,
        depth: usize,
    ) -> Result<serde_json::Value, String> {
        if entries.is_empty() {
            // List or table? The schema decides where it matters (`make_empty_lists`).
            return Ok(serde_json::Value::Object(Map::new()));
        }
        let is_list = entries
            .iter()
            .all(|(key, _)| matches!(key, Value::Integer(_)));
        let is_map = entries
            .iter()
            .all(|(key, _)| matches!(key, Value::String(_)));
        if is_list {
            let mut slots: Vec<Option<Value>> = vec![None; entries.len()];
            for (key, value) in entries {
                let Value::Integer(index) = key else {
                    unreachable!("checked above");
                };
                let slot = usize::try_from(index)
                    .ok()
                    .and_then(|i| i.checked_sub(1))
                    .and_then(|i| slots.get_mut(i));
                match slot {
                    Some(slot) => *slot = Some(value),
                    None => {
                        return Err(self.error("a list has to be numbered 1, 2, 3... without gaps"));
                    }
                }
            }
            let mut items = Vec::with_capacity(slots.len());
            for (i, slot) in slots.into_iter().enumerate() {
                let value = slot.ok_or_else(|| {
                    self.error("a list has to be numbered 1, 2, 3... without gaps")
                })?;
                self.path.push(format!("[{}]", i + 1));
                let item = self.value(&value, depth + 1);
                self.path.pop();
                items.push(item?);
            }
            return Ok(serde_json::Value::Array(items));
        }
        if !is_map {
            return Err(self.error(
                "a table has to be a list (keys 1, 2, 3...) or a map (string keys), not both",
            ));
        }
        let mut map = Map::new();
        for (key, value) in entries {
            let Value::String(key) = key else {
                unreachable!("checked above");
            };
            let Ok(key) = key.to_str().map(|k| k.to_string()) else {
                return Err(self.error("a key is not valid UTF-8"));
            };
            self.path.push(key.clone());
            let converted = self.value(&value, depth + 1);
            self.path.pop();
            map.insert(key, converted?);
        }
        Ok(serde_json::Value::Object(map))
    }
}

/// A TOML value as a Lua value, for `toml()`. The loader has already refused what Lua can't hold.
fn from_json(lua: &Lua, value: &serde_json::Value, depth: usize) -> Result<Value, String> {
    if depth >= MAX_DEPTH * 2 {
        return Err("the TOML is nested too deeply".to_owned());
    }
    let mlua_err = |err: mlua::Error| err.to_string();
    Ok(match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(flag) => Value::Boolean(*flag),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(int) => Value::Integer(int),
            None => Value::Number(number.as_f64().unwrap_or(f64::NAN)),
        },
        serde_json::Value::String(text) => {
            Value::String(lua.create_string(text).map_err(mlua_err)?)
        }
        serde_json::Value::Array(items) => {
            let table = lua.create_table().map_err(mlua_err)?;
            for (i, item) in items.iter().enumerate() {
                table
                    .raw_set(i + 1, from_json(lua, item, depth + 1)?)
                    .map_err(mlua_err)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(map) => {
            let table = lua.create_table().map_err(mlua_err)?;
            for (key, item) in map {
                table
                    .raw_set(key.as_str(), from_json(lua, item, depth + 1)?)
                    .map_err(mlua_err)?;
            }
            Value::Table(table)
        }
    })
}
