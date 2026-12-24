use std::time::{Duration, Instant};

use serde_json::json;
use splinter_ipc::interest::Edge;

use super::super::rig::{Rig, whole_log};
use super::*;
use crate::config::paths::LuaKind;

const PRINT: &str =
    "function(value, channel) print('got ' .. channel .. '=' .. tostring(value)) end";

/// A script that prints what each of `patterns` brings.
fn printing(patterns: &[&str]) -> String {
    let line = |pattern: &&str| format!("subscribe('{pattern}', {PRINT})\n");
    patterns.iter().map(line).collect()
}

// --- state.get ---------------------------------------------------------------------------------

#[test]
fn state_get_gives_the_cached_value_or_nil() {
    let mut rig = Rig::start(
        "subscribe('ui.go', function()
           print('cpu ' .. state.get('system.cpu').percent)
           print('battery ' .. tostring(state.get('power.battery')))
           print('null ' .. tostring(state.get('ui.nothing')))
         end)",
    );
    rig.publish("system.cpu", json!({ "percent": 12.5 }));
    rig.publish("ui.nothing", json!(null));
    rig.publish("ui.go", json!(1));
    rig.says("cpu 12.5");
    rig.says("battery nil");
    rig.says("null nil");
}

#[test]
fn state_get_is_nil_at_startup_and_live_on_reload() {
    let script = "print('at load ' .. tostring(state.get('ui.x')))";
    // Nobody can answer before the loop runs. Waiting for that would fail the script.
    let mut rig = Rig::before_the_loop(script);
    assert_eq!(rig.count("at load nil"), 1);
    rig.connect();
    rig.publish("ui.x", json!(7));
    rig.reload(script);
    assert_eq!(rig.count("at load 7"), 1);
}

#[test]
fn a_main_loop_that_does_not_answer_costs_a_reload_only_its_time_limit() {
    let mut rig = Rig::start("");
    let layer = rig.dir.layer(LuaKind::User, "state.get('ui.x')");
    let (answer, answers) = std::sync::mpsc::channel();
    let started = Instant::now();
    rig.host
        .configure(vec![layer], move |results| {
            let _ = answer.send(results);
        })
        .unwrap();
    // No turn happens meanwhile.
    let results = answers.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(started.elapsed() < Duration::from_millis(2500));
    assert!(results[0].outcome.is_err());
}

// --- arguments and rights ----------------------------------------------------------------------

/// What `expression` raises while the file runs, and in a callback.
fn raises(expression: &str) -> [String; 2] {
    let attempt =
        format!("print('raised ' .. tostring(select(2, pcall(function() {expression} end))))");
    let mut rig = Rig::start(&format!(
        "{attempt}\nsubscribe('ui.go', function() {attempt} end)"
    ));
    rig.publish("ui.go", json!(1));
    rig.until("both errors", |rig| rig.count("raised ") == 2);
    let log = rig.log();
    let mut errors = log
        .lines()
        .filter_map(|line| line.split_once("raised "))
        .map(|(_, error)| error.to_owned());
    [errors.next().unwrap(), errors.next().unwrap()]
}

#[test]
fn bad_channels_are_errors_with_a_line_wherever_they_happen() {
    for (channel, message) in [
        ("system.cqu", "unknown event channel `system.cqu`"),
        (
            "audio.set_volume",
            "`audio.set_volume` is a command, not an event",
        ),
        ("Not A Channel", "this is not a valid channel name"),
        ("\\255", "this is not a valid channel name"),
    ] {
        for (call, name) in [
            (format!("state.get('{channel}')"), "state.get"),
            (format!("subscribe('{channel}', print)"), "subscribe"),
        ] {
            assert_eq!(
                raises(&call),
                [
                    format!("shell.lua:1: {name}: {message}"),
                    format!("shell.lua:2: {name}: {message}")
                ]
            );
        }
    }
    assert!(raises("state.get('system.*')")[0].ends_with("not a valid channel name"));
    assert!(raises("state.get()")[0].contains("string expected, got nil"));
    assert!(raises("subscribe('ui.x')")[0].contains("function expected, got nil"));
}

#[test]
fn password_channels_are_closed() {
    for channel in [
        "auth.prompt",
        "auth.result",
        "auth.*",
        "polkit.request",
        "polkit.*",
        "greetd.state",
        "greetd.*",
    ] {
        let root = channel.split('.').next().unwrap();
        let message = format!("`{root}.*` handles passwords and is not available in Lua");
        for error in raises(&format!("subscribe('{channel}', print)")) {
            assert!(error.ends_with(&message), "{error}");
        }
    }
    assert!(raises("state.get('greetd.state')")[1].contains("not available in Lua"));
}

#[test]
fn every_channel_of_a_secret_command_has_a_closed_root() {
    let secret: Vec<_> = schema::commands()
        .filter(|spec| schema::is_secret_command(spec.channel))
        .collect();
    assert!(secret.len() >= 3);
    for spec in secret {
        assert!(check_root(spec.channel).is_err(), "{}", spec.channel);
    }
}

// --- subscribe ---------------------------------------------------------------------------------

#[test]
fn callbacks_get_the_cached_value_then_events_on_the_lua_thread() {
    let mut rig = Rig::before_the_loop(&printing(&["ui.a"]));
    rig.connect();
    rig.publish("ui.a", json!("cached"));
    rig.says("got ui.a=cached");
    rig.publish("ui.a", json!("fresh"));
    rig.says("got ui.a=fresh");
    // `lua` is the thread's name in the log.
    assert!(
        rig.log()
            .lines()
            .filter(|line| line.contains("got "))
            .all(|line| line.contains(" lua "))
    );
    assert_eq!(rig.count("got "), 2);
}

#[test]
fn prefixes_work_as_on_the_bus() {
    let mut rig = Rig::start(&printing(&["system.*"]));
    rig.until("the subscription", |rig| {
        rig.broker.watchers("system.cpu") == 1
    });
    assert_eq!(rig.broker.watchers("system.memory"), 1);
    rig.publish("ui.x", json!(1));
    rig.publish("system.cpu", json!({ "percent": 1.0 }));
    rig.says("got system.cpu=table");
    assert_eq!(rig.count("got "), 1);
}

#[test]
fn a_failing_callback_is_logged_with_its_line_and_stays() {
    let mut rig = Rig::start(&format!(
        "subscribe('ui.a', function(value)\n  local t\n  print('try ' .. value)\n  t.x = 1\nend)\n{}",
        printing(&["ui.a"])
    ));
    rig.publish("ui.a", json!(1));
    rig.says("got ui.a=1");
    rig.publish("ui.a", json!(2));
    rig.says("got ui.a=2");
    assert_eq!((rig.count("try 1"), rig.count("try 2")), (1, 1));
    let error = "lua splinter_shell::lua::bus: lua: <dir>/shell.lua:4: attempt to index a nil \
                 value (local 't') (in the callback for `ui.a`, subscribed on line 1)";
    assert_eq!(rig.count(error), 2, "{}", rig.log());
    assert_eq!(rig.count(" ERROR "), 2);
}

#[test]
fn an_error_without_a_line_still_names_the_subscription() {
    let mut rig = Rig::start("subscribe('ui.a', function() error('plain', 0) end)");
    rig.publish("ui.a", json!(1));
    rig.says("<dir>/shell.lua: plain (in the callback for `ui.a`, subscribed on line 1)");
}

#[test]
fn a_callback_that_subscribes_and_then_fails_disturbs_nobody() {
    let mut rig = Rig::start(&format!(
        "subscribe('ui.a', function()\n subscribe('ui.b', {PRINT})\n error('after')\nend)\n{}",
        printing(&["ui.a", "ui.b"])
    ));
    rig.publish("ui.b", json!("old"));
    rig.publish("ui.a", json!(1));
    rig.says("shell.lua:3: after");
    // The new callback got the cached value; the one that was there didn't get it again.
    rig.until("the replay", |rig| rig.count("got ui.b=old") == 2);
    rig.publish("ui.b", json!("new"));
    rig.until("both", |rig| rig.count("got ui.b=new") == 2);
    rig.linger();
    assert_eq!(rig.count("got ui.b=old"), 2);
    assert_eq!(rig.count("got ui.a=1"), 1);
}

#[test]
fn subscriptions_have_a_limit() {
    let mut rig = Rig::start(
        "subscribe('ui.go', function()
           for i = 1, 300 do
             local ok, err = pcall(subscribe, 'ui.x', print)
             if not ok then print('stopped at ' .. i .. ': ' .. err) return end
           end
         end)",
    );
    rig.publish("ui.go", json!(1));
    rig.says("stopped at 256: ");
    assert!(rig.log().contains("the limit is 256 per file"));
}

#[test]
fn a_channel_that_a_plugin_declares_later_is_subscribed_then() {
    let mut rig = Rig::start(&printing(&["ext.hello.greeting", "bus.service.*"]));
    rig.linger();
    rig.broker
        .declare_channel("ext.hello.greeting", false)
        .unwrap();
    rig.turn(Duration::ZERO);
    assert_eq!(rig.broker.watchers("ext.hello.greeting"), 1);
    rig.publish("ext.hello.greeting", json!("hi"));
    rig.says("got ext.hello.greeting=hi");
    rig.broker
        .declare_channel("bus.service.hello", false)
        .unwrap();
    rig.turn(Duration::ZERO);
    rig.publish("bus.service.hello", json!("up"));
    rig.says("got bus.service.hello=up");
}

#[test]
fn a_failing_callback_does_not_log_a_plugin_channel() {
    let mut rig = Rig::start("subscribe('ext.hello.marker7', function() error('x') end)");
    rig.linger();
    rig.broker
        .declare_channel("ext.hello.marker7", false)
        .unwrap();
    rig.turn(Duration::ZERO);
    rig.publish("ext.hello.marker7", json!(1));
    rig.says("in the callback for `<plugin channel>`");
    assert!(!whole_log().contains("marker7"));
}

// --- behind a slow callback --------------------------------------------------------------------

/// A rig whose callback waits in `state.get`, so that it is slow for as long as the test likes.
/// `more` has to subscribe to a channel with a service, which shows that all subscriptions are in.
fn busy(more: &str) -> Rig {
    let mut rig = Rig::start(&format!(
        "subscribe('ui.block', function() print('blocked') state.get('ui.block') print('free') end)\n{more}"
    ));
    rig.until("the subscriptions", |rig| {
        rig.host
            .thread
            .as_ref()
            .is_some_and(|t| t.mailbox.is_empty())
            && !rig.transitions.is_empty()
    });
    rig.publish("ui.block", json!(1));
    rig.pass_on();
    // Its question has arrived and isn't answered.
    while rig.host.inbox.borrow().is_empty() {
        rig.dispatch(Duration::from_millis(50));
    }
    rig
}

#[test]
fn behind_a_slow_callback_only_the_latest_value_of_each_channel_waits() {
    let mut rig = busy(&printing(&["ui.a", "ui.b", "system.cpu"]));
    let started = Instant::now();
    for i in 0..500 {
        rig.publish("ui.a", json!(i));
        rig.publish("ui.b", json!(i * 2));
        rig.pass_on();
    }
    assert!(started.elapsed() < Duration::from_secs(2), "it waited");
    assert_eq!(rig.count("free"), 0);
    rig.says("got ui.b=998");
    assert_eq!(rig.count("got ui.a="), 1);
    assert_eq!(rig.count("got ui.b="), 1);
    assert_eq!(rig.count("got ui.a=499"), 1);
}

#[test]
fn ephemeral_events_all_arrive_up_to_the_limit_and_the_rest_are_reported() {
    let changed = |i: usize| json!({ "path": format!("/{i}") });
    let mut rig = busy(
        "local n, first = 0, nil
         subscribe('fs.changed', function(e)
           n = n + 1
           first = first or e.path
           if e.path == '/last' then print('n=' .. n .. ' first=' .. first) end
         end)
         subscribe('bus.dropped', function(e) print('missed ' .. e.count) end)",
    );
    for i in 0..TRANSIENT_QUEUE + 4 {
        rig.publish("fs.changed", changed(i));
        rig.pass_on();
    }
    rig.publish("fs.changed", json!({ "path": "/last" }));
    rig.pass_on();
    rig.says(&format!("n={TRANSIENT_QUEUE} first=/5"));
    assert_eq!(rig.count("missed 5"), 1);
    assert!(whole_log().contains("lua: 5 events were dropped"));
}

#[test]
fn a_callback_that_never_returns_is_stopped_and_stays() {
    let mut rig = Rig::start(
        "local spin = coroutine.wrap(function() while true do coroutine.yield() end end)
         local co = coroutine.create(function() coroutine.yield() while true do end end)
         coroutine.resume(co)
         subscribe('ui.a', function(value)
           print('called ' .. value)
           if value == 1 then while true do end end
           if value == 2 then while true do pcall(error) end end
           if value == 3 then while true do coroutine.resume(co) end end
           if value == 4 then while true do spin() end end
         end)",
    );
    let started = Instant::now();
    for value in 1..=5 {
        rig.publish("ui.a", json!(value));
        rig.says(&format!("called {value}"));
        if value < 5 {
            let stopped =
                "shell.lua:4: the callback for `ui.a` ran for longer than 1s and was stopped";
            rig.until("the stop", |rig| rig.count(stopped) == value);
        }
    }
    let took = started.elapsed();
    assert!(took > Duration::from_secs(4) && took < Duration::from_secs(8));
}

#[test]
fn an_idle_lua_thread_sleeps() {
    let mut rig = Rig::start(&printing(&["ui.a"]));
    rig.publish("ui.a", json!(1));
    rig.says("got ui.a=1");
    std::thread::sleep(Duration::from_millis(50));
    let before = switches();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(switches(), before);
    // Nor does it wake the main loop.
    rig.dispatch(Duration::ZERO);
    assert!(rig.host.inbox.borrow().is_empty());
}

/// Voluntary context switches of the threads named `lua`.
fn switches() -> u64 {
    let tasks = std::fs::read_dir("/proc/self/task").unwrap().flatten();
    tasks
        .filter_map(|task| std::fs::read_to_string(task.path().join("status")).ok())
        .filter(|status| status.starts_with("Name:\tlua\n"))
        .filter_map(|status| {
            let line = status
                .lines()
                .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))?;
            line.trim().parse::<u64>().ok()
        })
        .sum()
}

// --- generations -------------------------------------------------------------------------------

#[test]
fn nothing_is_subscribed_before_the_config_is_adopted() {
    let mut rig = Rig::start("");
    rig.reload(&printing(&["system.cpu"]));
    rig.linger();
    assert_eq!(rig.broker.watchers("system.cpu"), 0);
    rig.host.adopt();
    rig.until("the watcher", |rig| rig.broker.watchers("system.cpu") == 1);
}

#[test]
fn a_reload_replaces_the_subscriptions_without_a_gap() {
    let mut rig = Rig::start(&printing(&["system.cpu", "system.memory", "ui.a"]));
    rig.until("the watchers", |rig| rig.transitions.len() == 2);
    rig.reload(
        "subscribe('system.cpu', print)\nsubscribe('ui.a', function(v) print('new ' .. v) end)",
    );
    rig.host.adopt();
    rig.until("the change", |rig| {
        rig.broker.watchers("system.memory") == 0
    });
    // `system.cpu` never lost its watcher, so its service didn't stop.
    let after: Vec<_> = rig.transitions[2..]
        .iter()
        .map(|t| (t.channel.as_str(), t.edge))
        .collect();
    assert_eq!(after, [("system.memory", Edge::Last)]);
    rig.publish("ui.a", json!(1));
    rig.says("new 1");
    rig.linger();
    assert_eq!(rig.count("got ui.a"), 0);
}

#[test]
fn a_failed_reload_changes_nothing() {
    let mut rig = Rig::start(&printing(&["system.cpu", "ui.a"]));
    rig.until("the watcher", |rig| rig.transitions.len() == 1);
    // One whose script fails after subscribing, and one refused for another reason.
    for script in [
        "subscribe('system.memory', print)\nerror('no')",
        "subscribe('system.memory', print)",
    ] {
        rig.reload(script);
        rig.host.discard();
        rig.linger();
        assert_eq!(rig.broker.watchers("system.memory"), 0);
    }
    assert_eq!(rig.transitions.len(), 1, "nobody came or went");
    rig.publish("ui.a", json!(1));
    rig.says("got ui.a=1");
}

#[test]
fn letting_the_thread_go_ends_its_subscriptions() {
    let mut rig = Rig::start(&printing(&["system.cpu"]));
    rig.until("the watcher", |rig| rig.broker.watchers("system.cpu") == 1);
    rig.host.abandon();
    rig.turn(Duration::ZERO);
    assert_eq!(rig.broker.watchers("system.cpu"), 0);
    assert_eq!(rig.transitions.last().map(|t| t.edge), Some(Edge::Last));
}

#[test]
fn a_thread_that_was_let_go_cannot_subscribe_or_ask() {
    let mut rig = busy("subscribe('ui.block', function() end)\nsubscribe('system.cpu', print)");
    rig.host.abandon();
    // The question was on its way when the thread was let go: it ends, unanswered.
    rig.says("shell.lua:1: state.get: the shell did not answer");
    rig.linger();
    assert_eq!(rig.broker.watchers("system.cpu"), 0);
}

// --- values ------------------------------------------------------------------------------------

#[test]
fn values_arrive_as_lua_has_them() {
    let mut rig = Rig::start(
        "subscribe('ui.a', function(v)
           print(math.type(v.int), v.int, math.type(v.big), math.type(v.whole), v.exact == 9007199254740993)
           print('null ' .. tostring(v.null), 'list ' .. #v.list, 'empty ' .. type(v.empty), v.text)
         end)",
    );
    rig.publish(
        "ui.a",
        json!({
            "int": i64::MIN, "big": u64::MAX, "whole": 2.0, "exact": 9_007_199_254_740_993_i64,
            "null": null, "list": [1, 2, 3], "empty": [], "text": "é\u{0}x",
        }),
    );
    rig.says("integer\t-9223372036854775808\tfloat\tfloat\ttrue");
    rig.says("null nil\tlist 3\tempty table\té");
}

#[test]
fn an_event_too_big_for_the_vm_is_an_error_like_any_other() {
    let mut rig = Rig::start(&printing(&["ui.a"]));
    rig.publish("ui.a", json!("x".repeat(80 << 20)));
    rig.says("not enough memory");
    rig.publish("ui.a", json!("small"));
    rig.says("got ui.a=small");
}
