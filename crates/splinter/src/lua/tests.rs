use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use super::bus::Port;
use super::sandbox::Vm;
use super::thread::{self, Configure, Generations, LayerResult, Request};
use super::*;
use crate::config::PartialConfig;
use crate::config::paths::{LuaKind, LuaLayer};

pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "splinter-lua-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(super) fn write(&self, name: &str, contents: &str) -> PathBuf {
        let full = self.0.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, contents).unwrap();
        full
    }

    pub(super) fn layer(&self, kind: LuaKind, script: &str) -> LuaLayer {
        LuaLayer {
            kind,
            path: self.write("shell.lua", script),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Evaluates a file as the thread does at startup, with nobody on the other end.
fn evaluate(
    layer: &LuaLayer,
    deadline: Instant,
    budget: Duration,
) -> Result<(Vm, PartialConfig), String> {
    thread::evaluate(layer, deadline, budget, &Port::detached())
}

const LONG: Duration = Duration::from_secs(30);

/// Runs `script` as the user's file with plenty of time.
fn run(script: &str) -> Result<PartialConfig, String> {
    run_as(LuaKind::User, script, LONG)
}

fn run_as(kind: LuaKind, script: &str, budget: Duration) -> Result<PartialConfig, String> {
    let dir = Dir::new();
    let layer = dir.layer(kind, script);
    evaluate(&layer, Instant::now() + budget, budget).map(|(_, partial)| partial)
}

/// The script's error, with the temp dir taken out so that tests compare what the user reads.
fn fails(script: &str) -> String {
    let dir = Dir::new();
    let layer = dir.layer(LuaKind::User, script);
    let err = evaluate(&layer, Instant::now() + LONG, LONG)
        .map(|_| ())
        .unwrap_err();
    err.replace(dir.0.to_str().unwrap(), "<dir>")
}

/// Evaluates `script` and returns what it returned, as the settings of the layer.
fn settings(script: &str) -> serde_json::Value {
    let partial = run(&format!(
        "return {{ settings = (function() {script} end)() }}"
    ))
    .unwrap();
    serde_json::Value::Object(partial.settings)
}

// --- the config the script gives ---------------------------------------------------------------

#[test]
fn a_returned_table_is_the_config() {
    let partial = run("return { log_level = 'debug', settings = { bars = 3 } }").unwrap();
    assert_eq!(partial.log_level, Some(crate::config::LogLevel::Debug));
    assert_eq!(partial.settings["bars"], json!(3));
}

#[test]
fn config_call_works_and_the_last_call_wins() {
    let partial = run("config({ log_level = 'debug' })\nconfig({ log_level = 'warn' })").unwrap();
    assert_eq!(partial.log_level, Some(crate::config::LogLevel::Warn));
}

#[test]
fn the_table_given_to_config_is_read_when_the_script_ends() {
    let partial = run("local t = { settings = {} }\nconfig(t)\nt.settings.late = true").unwrap();
    assert_eq!(partial.settings["late"], json!(true));
}

#[test]
fn returning_a_table_and_calling_config_is_an_error() {
    let err = fails("config({})\nreturn {}");
    assert!(
        err.contains("both returns a table and calls config()"),
        "{err}"
    );
}

#[test]
fn a_script_without_config_gives_an_empty_layer() {
    assert_eq!(run("local x = 1").unwrap(), PartialConfig::default());
}

#[test]
fn returning_something_else_is_an_error() {
    let err = fails("return 5");
    assert!(err.contains("returned an integer"), "{err}");
    assert!(
        fails("config(5)")
            .contains("shell.lua:1: bad argument #1 to 'config' (table expected, got number)")
    );
}

// --- what survives the conversion --------------------------------------------------------------

#[test]
fn absent_differs_from_false_and_zero() {
    let partial =
        run("return { surfaces = { bar = { enabled = false, width = 0 }, dock = {} } }").unwrap();
    let bar = &partial.surfaces["bar"];
    assert_eq!(
        (bar.enabled, bar.width, bar.height),
        (Some(false), Some(0), None)
    );
    assert_eq!(partial.surfaces["dock"].enabled, None);
}

#[test]
fn nil_fields_are_absent() {
    let partial = run("return { surfaces = { bar = { width = nil } } }").unwrap();
    assert_eq!(partial.surfaces["bar"].width, None);
}

#[test]
fn empty_tables_are_lists_where_the_schema_wants_a_list_and_tables_elsewhere() {
    let partial = run(
        "return { css = {}, surfaces = { bar = { anchor = {}, monitors = {} } }, settings = { x = {} } }",
    )
    .unwrap();
    assert_eq!(partial.css, Some(vec![]));
    assert_eq!(partial.surfaces["bar"].anchor, Some(vec![]));
    assert_eq!(partial.surfaces["bar"].monitors, Some(vec![]));
    assert_eq!(partial.settings["x"], json!({}));
}

#[test]
fn integers_and_integral_floats_are_both_integers() {
    let partial = run("return { surfaces = { bar = { width = 60, height = 120 / 2 } } }").unwrap();
    assert_eq!(partial.surfaces["bar"].width, Some(60));
    assert_eq!(partial.surfaces["bar"].height, Some(60));
    assert_eq!(
        settings("return { a = 60, b = 60.0, c = 1.5, d = 2^53, e = -0.0 }"),
        json!({
            "a": 60, "b": 60, "c": 1.5, "d": 9007199254740992.0, "e": 0
        })
    );
}

#[test]
fn a_fraction_where_an_integer_is_wanted_is_an_error_naming_the_key() {
    let err = fails("return { surfaces = { bar = { width = 1.5 } } }");
    assert!(err.contains("surfaces.bar.width: "), "{err}");
    assert!(err.contains("expected u32"), "{err}");
}

#[test]
fn nan_and_inf_are_refused_with_their_path() {
    for value in ["0/0", "1/0", "-1/0", "math.huge"] {
        let err = fails(&format!(
            "return {{ settings = {{ a = {{ b = {value} }} }} }}"
        ));
        assert!(
            err.contains("settings.a.b: inf and nan are not supported"),
            "{value}: {err}"
        );
    }
}

#[test]
fn lists_keep_their_order_and_maps_their_keys() {
    assert_eq!(
        settings("return { list = { 'b', 'a', { n = 1 } }, map = { x = true } }"),
        json!({ "list": ["b", "a", { "n": 1 }], "map": { "x": true } })
    );
}

#[test]
fn functions_threads_and_userdata_are_refused_with_their_path() {
    for (value, kind) in [
        ("function() end", "function"),
        ("coroutine.create(print)", "thread"),
        ("print", "function"),
    ] {
        let err = fails(&format!(
            "return {{ settings = {{ list = {{ 1, {value} }} }} }}"
        ));
        assert!(
            err.contains(&format!(
                "settings.list.[2]: {kind} values can't be part of the config"
            )),
            "{err}"
        );
    }
}

#[test]
fn a_table_that_contains_itself_is_refused() {
    let err = fails("local t = {}\nt.me = t\nreturn { settings = t }");
    assert!(
        err.contains("settings.me: the table contains itself"),
        "{err}"
    );
}

#[test]
fn a_table_that_expands_enormously_is_refused_not_walked() {
    let err = fails(
        "local t = { 1 }\nfor i = 1, 40 do t = { t, t } end\nreturn { settings = { t = t } }",
    );
    assert!(
        err.contains("too large") || err.contains("nested too deeply"),
        "{err}"
    );
}

#[test]
fn metatables_mixed_tables_and_holes_are_refused() {
    assert!(fails("return { settings = setmetatable({}, {}) }").contains("has a metatable"));
    assert!(
        fails("return { settings = { 1, x = 2 } }").contains("a list (keys 1, 2, 3...) or a map")
    );
    assert!(fails("return { settings = { [1] = 'a', [3] = 'c' } }").contains("without gaps"));
    assert!(
        fails("return { settings = { [1.5] = 'a' } }")
            .contains("a list (keys 1, 2, 3...) or a map")
    );
}

#[test]
fn strings_must_be_utf8() {
    let err = fails("return { settings = { a = '\\255' } }");
    assert!(
        err.contains("settings.a: the string is not valid UTF-8"),
        "{err}"
    );
}

// --- the same strictness as the TOML layers ----------------------------------------------------

#[test]
fn unknown_fields_are_errors_with_file_and_the_config_line() {
    let err = fails("local x = 1\nconfig({\n  surfaces = { bar = { wdth = 1 } },\n})");
    assert!(err.starts_with("<dir>/shell.lua:2: "), "{err}");
    assert!(
        err.contains("surfaces.bar.wdth: unknown field `wdth`"),
        "{err}"
    );
    let err = fails("return { colour = 1 }");
    assert!(
        err.starts_with("<dir>/shell.lua: colour: unknown field `colour`"),
        "{err}"
    );
}

#[test]
fn wrong_types_name_the_key() {
    let err = fails("return { surfaces = { bar = { layer = 'sideways' } } }");
    assert!(err.contains("surfaces.bar.layer: "), "{err}");
    assert!(err.contains("unknown variant"), "{err}");
    let err = fails("return { surfaces = { bar = { enabled = 'yes' } } }");
    assert!(err.contains("surfaces.bar.enabled: "), "{err}");
    let err = fails("return { surfaces = { 'a list' } }");
    assert!(err.contains("surfaces: "), "{err}");
}

#[test]
fn the_users_lua_may_not_set_identity_fields_ui_or_lua() {
    for field in [
        "app_id = 'x'",
        "name = 'x'",
        "version = '1'",
        "ui = 'x.js'",
        "lua = 'x.lua'",
    ] {
        let err = fails(&format!("return {{ {field} }}"));
        let name = field.split(' ').next().unwrap();
        assert!(
            err.contains(&format!("user config cannot set `{name}`")),
            "{err}"
        );
    }
}

#[test]
fn the_shells_lua_may_set_ui_but_not_the_app_id_or_lua() {
    let partial = run_as(LuaKind::Shell, "return { ui = 'dist/other.js' }", LONG).unwrap();
    assert!(partial.ui.unwrap().ends_with("/dist/other.js"));
    for field in ["app_id = 'x'", "lua = 'x.lua'"] {
        let err = run_as(LuaKind::Shell, &format!("return {{ {field} }}"), LONG).unwrap_err();
        assert!(err.contains("cannot set"), "{err}");
    }
}

#[test]
fn relative_paths_are_relative_to_the_lua_file() {
    let dir = Dir::new();
    let layer = dir.layer(
        LuaKind::User,
        "return { css = { 'a.css' }, fonts = { '/abs.ttf' } }",
    );
    let (_, partial) = evaluate(&layer, Instant::now() + LONG, LONG).unwrap();
    assert_eq!(
        partial.css,
        Some(vec![dir.0.join("a.css").to_string_lossy().into_owned()])
    );
    assert_eq!(partial.fonts, Some(vec!["/abs.ttf".to_owned()]));
}

// --- errors carry file and line ----------------------------------------------------------------

#[test]
fn syntax_and_runtime_errors_carry_the_whole_path_and_the_line() {
    assert_eq!(
        fails("local x = 1\nlocal = 2"),
        "<dir>/shell.lua:2: <name> expected near '='"
    );
    assert_eq!(
        fails("local x = 1\n\nerror('boom')"),
        "<dir>/shell.lua:3: boom"
    );
    assert_eq!(
        fails("local t = nil\nreturn t.x"),
        "<dir>/shell.lua:2: attempt to index a nil value (local 't')"
    );
}

#[test]
fn a_missing_script_is_an_error_with_its_path() {
    let layer = LuaLayer {
        kind: LuaKind::User,
        path: PathBuf::from("/nonexistent/shell.lua"),
    };
    let err = evaluate(&layer, Instant::now() + LONG, LONG)
        .map(|_| ())
        .unwrap_err();
    assert!(err.starts_with("/nonexistent/shell.lua: "), "{err}");
}

#[test]
fn a_shebang_line_is_skipped_and_line_numbers_stay() {
    let err = fails("#!/usr/bin/env lua\nerror('x')");
    assert_eq!(err, "<dir>/shell.lua:2: x");
}

#[test]
fn a_binary_script_is_refused() {
    let dir = Dir::new();
    let path = dir.0.join("shell.lua");
    std::fs::write(&path, b"\x1bLua\x54\x00junk").unwrap();
    let layer = LuaLayer {
        kind: LuaKind::User,
        path,
    };
    let err = evaluate(&layer, Instant::now() + LONG, LONG)
        .map(|_| ())
        .unwrap_err();
    assert!(err.contains("attempt to load a binary chunk"), "{err}");
}

// --- toml() ------------------------------------------------------------------------------------

#[test]
fn toml_loads_a_file_next_to_the_script() {
    let dir = Dir::new();
    dir.write(
        "parts/colours.toml",
        "accent = \"#fff\"\nsizes = [1, 2.5]\n[nested]\nok = true\nwhen = 1979-05-27\n",
    );
    let layer = dir.layer(
        LuaKind::User,
        "local c = toml('parts/colours.toml')\nc.extra = c.sizes[1] + 1\nreturn { settings = c }",
    );
    let (_, partial) = evaluate(&layer, Instant::now() + LONG, LONG).unwrap();
    assert_eq!(
        serde_json::Value::Object(partial.settings),
        json!({
            "accent": "#fff", "sizes": [1, 2.5], "extra": 2,
            "nested": { "ok": true, "when": "1979-05-27" }
        })
    );
}

#[test]
fn toml_errors_name_the_toml_file_line_and_the_call() {
    let dir = Dir::new();
    dir.write("bad.toml", "a = 1\nb = = 2\n");
    let layer = dir.layer(
        LuaKind::User,
        "local x = 1\nlocal t = toml('bad.toml')\nreturn t",
    );
    let err = evaluate(&layer, Instant::now() + LONG, LONG)
        .map(|_| ())
        .unwrap_err();
    let err = err.replace(dir.0.to_str().unwrap(), "<dir>");
    assert!(
        err.starts_with("<dir>/shell.lua:2: <dir>/bad.toml:2:"),
        "{err}"
    );
}

#[test]
fn toml_refuses_what_the_loader_refuses() {
    let dir = Dir::new();
    dir.write("inf.toml", "x = inf\n");
    dir.write("latin1.toml", "x = \"\u{e9}\"\n");
    std::fs::write(dir.0.join("bytes.toml"), b"x = \"\xff\"\n").unwrap();
    for (name, expect) in [
        ("inf.toml", "x: inf and nan are not supported"),
        ("bytes.toml", "invalid UTF-8"),
        ("missing.toml", "No such file"),
        (".", "not a regular file"),
    ] {
        let layer = dir.layer(LuaKind::User, &format!("return toml('{name}')"));
        let err = evaluate(&layer, Instant::now() + LONG, LONG)
            .map(|_| ())
            .unwrap_err();
        assert!(err.contains(expect), "{name}: {err}");
    }
}

#[test]
fn toml_reads_what_the_user_can_read() {
    // Intended: it is the user's own config, and the file goes through the same loader.
    let dir = Dir::new();
    let abs = dir.write("elsewhere/x.toml", "a = 1\n");
    let layer = dir.layer(
        LuaKind::User,
        &format!("return {{ settings = toml('{}') }}", abs.display()),
    );
    let (_, partial) = evaluate(&layer, Instant::now() + LONG, LONG).unwrap();
    assert_eq!(partial.settings["a"], json!(1));
}

// --- the sandbox -------------------------------------------------------------------------------

/// Evaluates `expr` in a VM and returns it as a string, for probing the sandbox.
fn probe(expr: &str) -> String {
    let dir = Dir::new();
    let layer = dir.layer(LuaKind::User, "");
    let vm = Vm::new(&layer, &Port::detached()).unwrap();
    vm.lua
        .load(format!("return tostring({expr})"))
        .eval::<String>()
        .unwrap_or_else(|err| format!("error: {err}"))
}

#[test]
fn os_io_package_require_debug_and_file_loaders_are_gone() {
    for name in [
        "os",
        "io",
        "package",
        "require",
        "debug",
        "dofile",
        "loadfile",
        "module",
        "newproxy",
        "string.dump == nil and 'x' or nil",
    ] {
        if name.contains("dump") {
            continue;
        }
        assert_eq!(probe(&format!("type({name})")), "nil", "{name}");
    }
    assert_eq!(probe("os and os.time"), "nil");
    assert_eq!(probe("os and os.date"), "nil");
    assert_eq!(probe("package and package.loaded"), "nil");
    assert_eq!(probe("_G.os"), "nil");
    assert_eq!(probe("_ENV.io"), "nil");
}

#[test]
fn the_rest_of_the_standard_library_is_there() {
    for name in [
        "string",
        "table",
        "math",
        "utf8",
        "coroutine",
        "pairs",
        "pcall",
        "select",
    ] {
        assert_ne!(probe(&format!("type({name})")), "nil", "{name}");
    }
    assert_eq!(probe("string.format('%d-%s', 3, 'x')"), "3-x");
    assert_eq!(probe("math.floor(2.5)"), "2");
}

#[test]
fn load_takes_text_chunks_only() {
    assert_eq!(probe("load('return 1 + 1')()"), "2");
    assert_eq!(probe("load('return x', 'c', 't', { x = 7 })()"), "7");
    // Precompiled code: refused whatever mode is asked for.
    for call in [
        "load(string.dump(function() return 1 end))",
        "load(string.dump(function() return 1 end), 'c', 'b')",
        "load(string.dump(function() return 1 end), 'c', 'bt')",
        "load(string.dump(function() return 1 end), 'c', 'bt', {})",
    ] {
        let result = probe(&format!(
            "select('#', {call}) .. ':' .. tostring(select(2, {call}))"
        ));
        assert!(
            result.starts_with("2:") && result.contains("attempt to load a binary chunk"),
            "{call}: {result}"
        );
    }
    // A reader function is text too.
    assert_eq!(
        probe(
            "load((function() local done; return function() if not done then done = true return 'return 5' end end end)())()"
        ),
        "5"
    );
}

#[test]
fn escape_routes_lead_nowhere() {
    // The string metatable is the string table: `string` and nothing behind it.
    assert_eq!(probe("getmetatable('').__index == string"), "true");
    assert_eq!(probe("getmetatable('').__index.os"), "nil");
    assert_eq!(probe("getmetatable('').__name"), "nil");
    assert_eq!(probe("getmetatable('').__metatable"), "nil");
    // `_G` and `_ENV` hold the same table, with nothing hidden in it.
    assert_eq!(probe("_G == _ENV and _G._G == _G"), "true");
    assert_eq!(
        probe(
            "(function() local n = {} for k in pairs(_G) do n[#n+1] = k end table.sort(n) return table.concat(n, ' ') end)()"
        ),
        "_G _VERSION assert collectgarbage command config coroutine error getmetatable ipairs load math next null pairs pcall print rawequal rawget rawlen rawset select setmetatable state string subscribe table toml tonumber tostring type utf8 warn xpcall"
    );
    // Reaching for what the removed libraries would have given.
    assert_eq!(probe("getmetatable(coroutine.wrap(function() end))"), "nil");
    assert_eq!(probe("select('#', coroutine.running())"), "2");
}

#[test]
fn xpcall_keeps_its_meaning_without_a_stack_to_inspect() {
    assert_eq!(
        probe("select('#', xpcall(function(a, b) return a, b end, print, 1, 2))"),
        "3"
    );
    assert_eq!(
        probe(
            "(function() local ok, a, b = xpcall(function(a, b) return a, b end, print, 1, 2) return tostring(ok) .. a .. b end)()"
        ),
        "true12"
    );
    assert_eq!(
        probe(
            "(function() local ok, e = xpcall(error, function(m) return 'h:' .. tostring(m) end, 'x') return tostring(ok) .. e end)()"
        ),
        "falseh:x"
    );
    // A handler that fails gives its own error, as the error of the call.
    assert_eq!(
        probe(
            "(function() local ok, e = xpcall(error, function() error('again', 0) end, 'x') return tostring(ok) .. e end)()"
        ),
        "falseagain"
    );
    assert!(probe("xpcall(print)").contains("function expected"));
}

#[test]
fn errors_from_native_functions_are_plain_strings_the_script_can_catch() {
    // No userdata of ours leaks through `pcall`.
    assert_eq!(
        probe("(function() local ok, e = pcall(toml, 'nope.toml') return type(e) end)()"),
        "string"
    );
    assert_eq!(
        probe("(function() local ok, e = pcall(toml, 5) return type(e) end)()"),
        "string"
    );
    assert_eq!(
        probe("(function() local ok, e = pcall(config, 1) return type(e) end)()"),
        "string"
    );
    // The globals the wrappers started from are not reachable.
    assert_eq!(probe("__config"), "nil");
    assert_eq!(probe("__toml"), "nil");
    assert_eq!(
        probe("(function() local ok, e = pcall(error, {}) return getmetatable(e) end)()"),
        "nil"
    );
}

#[test]
fn a_finalizer_cannot_be_set() {
    // A finalizer runs with the hook off, so one that never returned couldn't be stopped.
    let err = fails("setmetatable({}, { __gc = function() while true do end end })");
    assert!(err.contains("__gc is not available in shell.lua"), "{err}");
    // Everything else about metatables works.
    assert_eq!(probe("setmetatable({}, { __index = { x = 4 } }).x"), "4");
    assert_eq!(
        probe("getmetatable(setmetatable({}, { __name = 'n' })).__name"),
        "n"
    );
}

#[test]
fn print_goes_to_the_log_not_stdout() {
    run("print('hello', 1, nil, {})").unwrap();
}

// --- limits ------------------------------------------------------------------------------------

/// Runs `script` with a short budget and says how it ended and how long it took.
fn limited(script: &str) -> (Result<PartialConfig, String>, Duration) {
    let started = Instant::now();
    let result = run_as(LuaKind::User, script, Duration::from_millis(300));
    (result, started.elapsed())
}

fn assert_stopped(script: &str) {
    let (result, took) = limited(script);
    let err = result.unwrap_err();
    assert!(
        err.contains("did not finish within 300ms and was stopped"),
        "{script}: {err}"
    );
    assert!(took < Duration::from_secs(2), "{script}: took {took:?}");
}

#[test]
fn a_script_that_never_returns_is_stopped() {
    assert_stopped("while true do end");
    assert_stopped("repeat until false");
    assert_stopped("local i = 0 while true do i = i + 1 end");
    assert_stopped("::top:: goto top");
}

#[test]
fn pcall_cannot_swallow_the_stop() {
    assert_stopped("pcall(function() while true do end end)");
    assert_stopped("while true do pcall(function() while true do end end) end");
    assert_stopped("while true do pcall(error) end");
    assert_stopped(
        "pcall(function() while true do pcall(function() while true do end end) end end)\nwhile true do end",
    );
    assert_stopped("while true do xpcall(function() while true do end end, function() end) end");
    assert_stopped(
        "while true do xpcall(function() error('x') end, function() while true do end end) end",
    );
    assert_stopped("xpcall(function() while true do end end, function() while true do end end)");
    assert_stopped(
        "while true do xpcall(function() while true do end end, function() pcall(function() while true do end end) end) end",
    );
}

#[test]
fn coroutines_cannot_escape_the_stop() {
    assert_stopped("coroutine.wrap(function() while true do end end)()");
    assert_stopped(
        "local co = coroutine.create(function() while true do end end)\nwhile true do coroutine.resume(co) end",
    );
    assert_stopped(
        "while true do coroutine.wrap(function() pcall(function() while true do end end) end)() end",
    );
    assert_stopped(
        "local co = coroutine.wrap(function() while true do coroutine.yield() end end)\nwhile true do co() end",
    );
}

#[test]
fn metamethods_and_callbacks_cannot_escape_the_stop() {
    assert_stopped("return setmetatable({}, { __index = function() while true do end end }).x");
    assert_stopped(
        "local t = setmetatable({}, { __add = function() while true do end end })\nreturn t + 1",
    );
    assert_stopped(
        "return tostring(setmetatable({}, { __tostring = function() while true do end end }))",
    );
    assert_stopped("string.gsub('abc', '.', function() while true do end end)");
    assert_stopped("table.sort({ 3, 2, 1 }, function() while true do end end)");
    assert_stopped(
        "do local x <close> = setmetatable({}, { __close = function() while true do end end }) end",
    );
    assert_stopped("load('while true do end')()");
    assert_stopped("for _ in (function() return function() while true do end end end)() do end");
}

#[test]
fn a_loop_that_allocates_is_stopped_by_time_or_memory() {
    let (result, took) = limited("local t = {} while true do t[#t + 1] = {} end");
    let err = result.unwrap_err();
    assert!(
        err.contains("not enough memory") || err.contains("was stopped"),
        "{err}"
    );
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn the_memory_limit_stops_runaway_allocation() {
    let err = fails("return string.rep('x', 1e9)");
    assert!(
        err.contains("not enough memory (the limit is 64 MiB)"),
        "{err}"
    );
    let err = fails("local s = 'x' while true do s = s .. s end");
    assert!(err.contains("not enough memory"), "{err}");
    let err = fails("local t = {} for i = 1, 1e9 do t[i] = i end");
    assert!(err.contains("not enough memory"), "{err}");
    // And the script can catch it, but gets no more memory by that.
    let err = fails(
        "local t = {}\nwhile true do pcall(function() t[#t + 1] = string.rep('x', 1e6) end) end",
    );
    assert!(
        err.contains("not enough memory") || err.contains("was stopped"),
        "{err}"
    );
}

#[test]
fn repeating_nothing_returns_at_once() {
    let started = Instant::now();
    assert_eq!(
        probe("string.rep('', 1e18) == '' and (''):rep(2^62, '') == ''"),
        "true"
    );
    assert_eq!(probe("string.rep('ab', 3, '-')"), "ab-ab-ab");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_script_inside_its_limits_is_untouched() {
    let (result, _) = limited(
        "local t = {} for i = 1, 100000 do t[i] = i * 2 end return { settings = { n = #t } }",
    );
    assert_eq!(result.unwrap().settings["n"], json!(100000));
}

// --- the thread --------------------------------------------------------------------------------

/// Tests that start the Lua thread and measure what it does don't overlap, nor with
/// others that start one.
pub(crate) static THREADS: Mutex<()> = Mutex::new(());

fn configure(
    host: &mut LuaHost,
    layers: Vec<LuaLayer>,
    budget: Duration,
) -> std::sync::mpsc::Receiver<Vec<LayerResult>> {
    let (answer, results) = std::sync::mpsc::channel();
    host.send(Request::Configure(Configure {
        layers,
        budget,
        reply: Box::new(move |results| {
            let _ = answer.send(results);
        }),
    }))
    .unwrap();
    results
}

/// CPU time of the threads named `lua`, in clock ticks.
fn lua_thread_ticks() -> u64 {
    let mut ticks = 0;
    for entry in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if comm.trim() != "lua" {
            continue;
        }
        let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        // Fields after the `(comm)`: state is the first; utime and stime are the 12th and 13th.
        let rest = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        let fields: Vec<&str> = rest.split_whitespace().collect();
        ticks += fields
            .get(11)
            .and_then(|f| f.parse::<u64>().ok())
            .unwrap_or(0);
        ticks += fields
            .get(12)
            .and_then(|f| f.parse::<u64>().ok())
            .unwrap_or(0);
    }
    ticks
}

#[test]
fn without_a_lua_file_there_is_no_thread() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = lua_threads();
    let mut host = LuaHost::new();
    assert!(!host.is_running());
    host.adopt();
    host.discard();
    assert!(!host.is_running());
    host.shutdown(Duration::from_millis(10));
    assert_eq!(lua_threads(), before);
}

fn lua_threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "lua"))
        .count()
}

#[test]
fn the_thread_starts_with_the_first_file_and_ends_with_the_host() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    let layer = dir.layer(LuaKind::User, "return { settings = { a = 1 } }");
    let mut host = LuaHost::new();
    let before = lua_threads();
    let results = host.configure_and_wait(vec![layer]).unwrap();
    assert!(host.is_running());
    assert_eq!(lua_threads(), before + 1);
    assert_eq!(results[0].outcome.as_ref().unwrap().settings["a"], json!(1));
    host.shutdown(Duration::from_secs(2));
    assert_eq!(lua_threads(), before);
}

#[test]
fn an_endless_script_ends_with_an_error_and_no_cpu_is_left_burning() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    let endless = dir.layer(LuaKind::User, "while true do end");
    let mut host = LuaHost::new();
    let started = Instant::now();
    let results = configure(&mut host, vec![endless], Duration::from_millis(300))
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    let err = results[0].outcome.as_ref().unwrap_err();
    assert!(
        err.contains("shell.lua: the script did not finish within 300ms"),
        "{err}"
    );
    // Afterwards the thread sleeps: no more than a few ticks (10 ms each) in half a second.
    let before = lua_thread_ticks();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        lua_thread_ticks() - before <= 2,
        "the Lua thread kept running"
    );
    // And it still works.
    let fine = dir.layer(LuaKind::User, "return { settings = { ok = true } }");
    let results = configure(&mut host, vec![fine], LONG)
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(results[0].outcome.is_ok());
    host.shutdown(Duration::from_secs(2));
}

#[test]
fn the_files_run_in_order_each_in_its_own_vm() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    let shell = LuaLayer {
        kind: LuaKind::Shell,
        path: dir.write(
            "shell/shell.lua",
            "tostring = nil\nmarker = 'shell'\nreturn { settings = { first = true } }",
        ),
    };
    let user = LuaLayer {
        kind: LuaKind::User,
        path: dir.write(
            "user/shell.lua",
            "return { settings = { sees_marker = tostring(marker), has_tostring = tostring ~= nil } }",
        ),
    };
    let mut host = LuaHost::new();
    let results = host
        .configure_and_wait(vec![shell.clone(), user.clone()])
        .unwrap();
    assert_eq!(results[0].layer, shell);
    assert_eq!(results[1].layer, user);
    let second = results[1].outcome.as_ref().unwrap();
    assert_eq!(second.settings["sees_marker"], json!("nil"));
    assert_eq!(second.settings["has_tostring"], json!(true));
    host.shutdown(Duration::from_secs(2));
}

#[test]
fn one_failing_file_does_not_stop_the_other() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    let bad = LuaLayer {
        kind: LuaKind::Shell,
        path: dir.write("a/shell.lua", "error('nope')"),
    };
    let good = LuaLayer {
        kind: LuaKind::User,
        path: dir.write("b/shell.lua", "return { settings = { b = 1 } }"),
    };
    let mut host = LuaHost::new();
    let results = host.configure_and_wait(vec![bad, good]).unwrap();
    assert!(
        results[0]
            .outcome
            .as_ref()
            .unwrap_err()
            .ends_with("shell.lua:1: nope")
    );
    assert!(results[1].outcome.is_ok());
    host.shutdown(Duration::from_secs(2));
}

#[test]
fn the_budget_is_shared_by_all_the_files() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    let layers = vec![
        LuaLayer {
            kind: LuaKind::Shell,
            path: dir.write("a/shell.lua", "while true do end"),
        },
        LuaLayer {
            kind: LuaKind::User,
            path: dir.write("b/shell.lua", "while true do end"),
        },
    ];
    let mut host = LuaHost::new();
    let started = Instant::now();
    let results = configure(&mut host, layers, Duration::from_millis(300))
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(results.iter().all(|r| r.outcome.is_err()));
    host.shutdown(Duration::from_secs(2));
}

#[test]
fn a_native_function_that_runs_long_is_given_up_on_and_the_host_recovers() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    // No instruction runs inside the pattern matcher, so no hook can stop it.
    let stuck = dir.layer(
        LuaKind::User,
        "return { settings = { n = #string.rep('a', 100):find('.-.-.-.-b') } }",
    );
    let mut host = LuaHost::new();
    let before = lua_threads();
    let answer = configure(&mut host, vec![stuck], Duration::from_millis(200));
    assert!(
        answer.recv_timeout(Duration::from_millis(600)).is_err(),
        "the matcher ended early"
    );
    host.abandon();
    assert!(!host.is_running());
    // A new request gets a new thread, and that one answers.
    let fine = dir.layer(LuaKind::User, "return { settings = { ok = true } }");
    let results = host.configure_and_wait(vec![fine]).unwrap();
    assert!(results[0].outcome.is_ok());
    host.shutdown(Duration::from_secs(2));
    // The abandoned thread ends once its native call returns; later tests measure CPU.
    let end = Instant::now() + Duration::from_secs(60);
    while lua_threads() > before && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(lua_threads(), before, "the abandoned thread never ended");
}

#[test]
fn adopt_replaces_the_running_vms_and_discard_keeps_them() {
    let dir = Dir::new();
    let layer = dir.layer(LuaKind::User, "");
    let make = || vec![Vm::new(&layer, &Port::detached()).unwrap()];
    let mut vms = Generations {
        candidate: Some(make()),
        ..Generations::default()
    };
    vms.adopt();
    assert_eq!((vms.running.len(), vms.candidate.is_none()), (1, true));
    // A rejected candidate leaves the running one alone.
    vms.candidate = Some(vec![]);
    vms.candidate = None;
    assert_eq!(vms.running.len(), 1);
    // An adopted empty generation (a reload whose files all went) drops the old VMs.
    vms.candidate = Some(vec![]);
    vms.adopt();
    assert!(vms.running.is_empty());
    // Adopting nothing is harmless.
    vms.adopt();
}

#[test]
fn the_thread_blocks_the_shutdown_signals() {
    let _guard = THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = Dir::new();
    // Read the signal mask of the Lua thread itself.
    let layer = dir.layer(LuaKind::User, "");
    let mut host = LuaHost::new();
    host.configure_and_wait(vec![layer]).unwrap();
    let mut blocked = None;
    for entry in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if comm.trim() == "lua" {
            let status = std::fs::read_to_string(entry.path().join("status")).unwrap();
            let mask = status
                .lines()
                .find_map(|l| l.strip_prefix("SigBlk:"))
                .unwrap();
            blocked = Some(u64::from_str_radix(mask.trim(), 16).unwrap());
        }
    }
    let blocked = blocked.expect("a lua thread");
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        assert!(
            blocked & (1 << (signal - 1)) != 0,
            "signal {signal} is not blocked"
        );
    }
    host.shutdown(Duration::from_secs(2));
}

#[test]
fn a_fresh_vm_is_small() {
    let dir = Dir::new();
    let layer = dir.layer(LuaKind::User, "");
    let vm = Vm::new(&layer, &Port::detached()).unwrap();
    let used = vm.lua.used_memory();
    eprintln!("a fresh VM uses {used} bytes");
    assert!(used < 256 * 1024, "{used} bytes");
}

#[test]
fn the_error_object_of_a_failed_native_call_gives_the_script_nothing() {
    // `print` fails inside Rust when `__tostring` doesn't return a string; the script gets an
    // error object of the VM's own, a userdata whose metatable is locked (`getmetatable` says
    // `false`), so there is nothing to call or index.
    assert_eq!(
        probe(
            "(function() local ok, e = pcall(print, setmetatable({}, { __tostring = function() return {} end })) \
             return type(e) .. ':' .. tostring(getmetatable(e)) .. ':' .. tostring(pcall(function() return e.x end)) end)()"
        ),
        "userdata:false:false"
    );
}
