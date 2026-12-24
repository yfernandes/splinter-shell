//! What a script gives the config: the globals `config()` and `toml()`, and turning the Lua table it
//! hands over into the same [`PartialConfig`] that a TOML file becomes.

use std::cell::RefCell;
use std::path::PathBuf;

use mlua::{Lua, Table, Value, Variadic};
use serde_json::Map;

use super::convert::{ToJson, from_json};
use crate::config::PartialConfig;
use crate::config::load::{LoadError, load_toml_fragment, parse_lua_layer};
use crate::config::paths::LuaLayer;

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
                .and_then(|value| from_json(lua, &value));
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
    let value = ToJson::CONFIG
        .table(&table)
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
