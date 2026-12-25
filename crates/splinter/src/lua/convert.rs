//! Values between Lua and JSON, for the config, for what the bus delivers and for command arguments.
//!
//! Written by hand instead of through serde, because serde would flatten what has to be told apart:
//! a field the script never mentioned (absent, so the layer below keeps its value) from one it set
//! to `false` or `0`. Everything is bounded: the tables come from a script, and one table can
//! expand to far more than its own size.

use mlua::{Lua, Table, Value};
use serde_json::{Map, Number};

/// Deepest nesting of a table. Real configs have four levels or so.
const MAX_DEPTH: usize = 32;

/// The most values one conversion visits. A table can contain the same table twice, so the size
/// of what it expands to can be far beyond the size of the script that built it.
const MAX_NODES: usize = 200_000;

/// How a Lua value becomes JSON.
pub struct ToJson {
    /// What the value is part of, for errors.
    noun: &'static str,
    /// The most bytes of strings and keys. The same string can be in a table many times.
    max_bytes: usize,
    /// Whether the global `null` stands for JSON's. Config has no use for it.
    null: bool,
    /// What `{}` becomes: Lua can't tell an empty list from an empty table.
    empty_is_list: bool,
}

impl ToJson {
    pub const CONFIG: Self = Self {
        noun: "the config",
        max_bytes: 16 << 20,
        null: false,
        // The schema decides where it matters (`make_empty_lists`).
        empty_is_list: false,
    };

    /// A megabyte is also the longest line a socket client may send.
    pub const ARGUMENTS: Self = Self {
        noun: "a command's arguments",
        max_bytes: 1 << 20,
        null: true,
        empty_is_list: false,
    };

    pub const ARGUMENTS_WITH_LISTS: Self = Self {
        empty_is_list: true,
        ..Self::ARGUMENTS
    };

    pub fn value(&self, value: &Value) -> Result<serde_json::Value, String> {
        Walk::new(self).value(value, 0)
    }

    /// At the top there is always a table.
    pub fn table(&self, table: &Table) -> Result<serde_json::Value, String> {
        Walk::new(self).table(table, 0)
    }
}

/// Converts a table, remembering where it is so that an error can say which key.
struct Walk<'a> {
    rules: &'a ToJson,
    path: Vec<String>,
    nodes: usize,
    bytes: usize,
    /// The tables on the way down; meeting one of them again is a cycle.
    open: Vec<*const std::ffi::c_void>,
}

impl<'a> Walk<'a> {
    fn new(rules: &'a ToJson) -> Self {
        Self {
            rules,
            path: Vec::new(),
            nodes: 0,
            bytes: 0,
            open: Vec::new(),
        }
    }

    /// Counts `text` before it is copied.
    fn count(&mut self, text: &str) -> Result<(), String> {
        self.bytes += text.len();
        if self.bytes > self.rules.max_bytes {
            return Err(self.error(&format!(
                "too large for {} (more than {} MiB of text)",
                self.rules.noun,
                self.rules.max_bytes >> 20
            )));
        }
        Ok(())
    }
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
            return Err(self.error(&format!(
                "too large for {} (more than {MAX_NODES} values)",
                self.rules.noun
            )));
        }
        Ok(match value {
            Value::Boolean(flag) => serde_json::Value::Bool(*flag),
            Value::Integer(int) => serde_json::Value::Number(Number::from(*int)),
            Value::Number(float) => self.float(*float)?,
            Value::String(text) => match text.to_str() {
                Ok(text) => {
                    self.count(&text)?;
                    serde_json::Value::String(text.to_string())
                }
                Err(_) => return Err(self.error("the string is not valid UTF-8")),
            },
            Value::Table(table) => self.table(table, depth)?,
            other if self.rules.null && other.is_null() => serde_json::Value::Null,
            // A `nil` in a table is absent and never gets here; a function, a coroutine or a
            // userdata has no JSON form.
            other => {
                return Err(self.error(&format!(
                    "{} values can't be part of {}",
                    other.type_name(),
                    self.rules.noun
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
            return Err(self.error("the table has a metatable; use a plain table"));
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
            return Ok(if self.rules.empty_is_list {
                serde_json::Value::Array(Vec::new())
            } else {
                serde_json::Value::Object(Map::new())
            });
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
            self.count(&key)?;
            self.path.push(key.clone());
            let converted = self.value(&value, depth + 1);
            self.path.pop();
            map.insert(key, converted?);
        }
        Ok(serde_json::Value::Object(map))
    }
}

/// A JSON value as a Lua value. `null` is `nil`, so a field that is `null` is absent and a list may
/// have holes. A number beyond 64-bit integers becomes a float.
pub fn from_json(lua: &Lua, value: &serde_json::Value) -> Result<Value, String> {
    to_lua(lua, value, 0)
}

fn to_lua(lua: &Lua, value: &serde_json::Value, depth: usize) -> Result<Value, String> {
    if depth >= MAX_DEPTH * 2 {
        return Err("the value is nested too deeply".to_owned());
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
                    .raw_set(i + 1, to_lua(lua, item, depth + 1)?)
                    .map_err(mlua_err)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(map) => {
            let table = lua.create_table().map_err(mlua_err)?;
            for (key, item) in map {
                table
                    .raw_set(key.as_str(), to_lua(lua, item, depth + 1)?)
                    .map_err(mlua_err)?;
            }
            Value::Table(table)
        }
    })
}
