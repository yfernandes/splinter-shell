use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

use calloop::channel::Event;
use serde_json::json;
use splinter_ipc::broker::{Outcome, RequestId};
use splinter_services::runtime::{Service, Services};

use super::super::bus::{Phase, Port};
use super::super::rig::{Rig, whole_log};
use super::super::sandbox::{Failure, Vm};
use super::super::tests::Dir;
use super::*;
use crate::config::paths::LuaKind;

/// A script that runs `body` when `ui.go` is published, with its value as `go`.
fn on_go(body: &str) -> String {
    format!("subscribe('ui.go', function(go)\n{body}\nend)")
}

fn go(rig: &mut Rig) {
    rig.publish("ui.go", json!(1));
}

/// Registers a command that nobody answers, and gives its requests.
fn unanswered(rig: &mut Rig, channel: &str) -> Rc<RefCell<Vec<(RequestId, Value)>>> {
    let requests: Rc<RefCell<Vec<(RequestId, Value)>>> = Rc::default();
    let asked = requests.clone();
    rig.broker
        .register_command(
            channel,
            Box::new(move |request, args| {
                asked.borrow_mut().push((request, args.clone()));
                Outcome::Pending
            }),
        )
        .unwrap();
    requests
}

// --- replies and errors ------------------------------------------------------------------------

#[test]
fn a_main_thread_command_returns_its_reply() {
    let mut rig = Rig::start(&on_go(
        "print('ok ' .. tostring(command('ui.set', { key = 'a', value = { n = 2 } }).ok))
         print('toggled ' .. tostring(command('ui.toggle', { key = 'b' }).value))
         print('now ' .. state.get('ui.a').n)",
    ));
    rig.publish("ui.b", json!(false));
    go(&mut rig);
    rig.says("now 2");
    assert_eq!((rig.count("ok true"), rig.count("toggled ")), (1, 1));
}

#[test]
fn a_services_thread_command_returns_its_reply() {
    let mut rig = Rig::start(&on_go(
        "print('set to ' .. command('brightness.set', { value = 40 }).value)
         command('brightness.set', { value = 41 })",
    ));
    let (mut services, messages) = Services::spawn().unwrap();
    let service = Service::new("brightness", |ctx, mut commands| async move {
        while let Some(command) = commands.recv().await {
            let args: Value = command.args().unwrap_or_default();
            if args["value"] == 41 {
                let error = ErrorPayload {
                    code: splinter_ipc::ErrorCode::Internal,
                    message: "no backlight".into(),
                };
                ctx.fail(command, error);
            } else {
                ctx.reply(command, &json!({ "ok": true, "value": args["value"] }));
            }
        }
        Ok(())
    })
    .command("brightness.set");
    services.register(&mut rig.broker, service).unwrap();
    let inbox = Rc::new(RefCell::new(VecDeque::new()));
    let queued = inbox.clone();
    rig.event_loop
        .handle()
        .insert_source(messages, move |event, _, ()| {
            if let Event::Msg(message) = event {
                queued.borrow_mut().push_back(message);
            }
        })
        .unwrap();
    go(&mut rig);
    rig.until("the error", |rig| {
        while let Some(message) = inbox.borrow_mut().pop_front() {
            services.apply(&mut rig.broker, message);
        }
        rig.log().contains("no backlight")
    });
    assert_eq!(rig.count("set to 40"), 1);
    assert!(
        rig.log()
            .contains("<dir>/shell.lua:3: command: `brightness.set`: no backlight"),
        "{}",
        rig.log()
    );
    services.shutdown(&mut rig.broker, Duration::from_secs(1));
}

#[test]
fn errors_are_strings_with_a_line() {
    let mut rig = Rig::start(&on_go(
        "local function try(...) print('raised ' .. select(2, pcall(function(...) local r = command(...) end, ...))) end
         try('ui.set', { key = 'x', valeu = 1 })
         try('no.such')
         try('system.cpu')
         try('Not A Channel')
         try('brightness.set', { value = 1 })
         try()",
    ));
    go(&mut rig);
    rig.until("all", |rig| rig.count("raised shell.lua:2: ") == 6);
    for error in [
        "command: `ui.set`: invalid payload for command 'ui.set': unknown field `valeu`",
        "command: `no.such`: unknown command 'no.such'",
        "command: `system.cpu`: channel 'system.cpu' is an event, not a command",
        "command: this is not a valid channel name",
        "command: `brightness.set`: no handler registered",
        "bad argument #1 to 'command' (string expected, got nil)",
    ] {
        assert_eq!(rig.count(error), 1, "{error}\n{}", rig.log());
    }
}

#[test]
fn an_uncaught_error_is_logged_with_file_and_line() {
    let mut rig = Rig::start(&on_go("command('no.such')"));
    go(&mut rig);
    rig.says("<dir>/shell.lua:2: command: `no.such`: unknown command 'no.such' (in the callback");
}

#[test]
fn commands_are_refused_while_the_file_runs() {
    let script = "print('raised ' .. select(2, pcall(function() local r = command('ui.set', { key = 'a', value = 1 }) end)))";
    let message = "raised shell.lua:1: command: commands work only in callbacks";
    let mut rig = Rig::before_the_loop(script);
    assert_eq!(rig.count(message), 1);
    rig.connect();
    rig.reload(script);
    assert_eq!(rig.count(message), 2);
    rig.host.adopt();
    rig.linger();
    assert_eq!(rig.broker.last_value("ui.a"), None);
}

// --- waiting -----------------------------------------------------------------------------------

#[test]
fn without_a_reply_it_raises_after_five_seconds_and_a_late_one_is_dropped() {
    let mut rig = Rig::start(&on_go(
        "local ok, err = pcall(command, 'brightness.set', { value = go })
         print('first ' .. tostring(ok) .. ' ' .. err)
         print('second ' .. command('brightness.set', { value = 2 }).value)
         print('third ' .. command('ui.set', { key = 'a', value = 1 }).ok and 'third')",
    ));
    let requests = unanswered(&mut rig, "brightness.set");
    let started = Instant::now();
    go(&mut rig);
    let mut slowest = Duration::ZERO;
    rig.until("the timeout", |rig| {
        // The loop goes on meanwhile, without waiting.
        let turn = Instant::now();
        rig.turn(Duration::ZERO);
        slowest = slowest.max(turn.elapsed());
        rig.count("first ") == 1
    });
    let waited = started.elapsed();
    assert!(waited >= COMMAND_TIMEOUT && waited < Duration::from_secs(7));
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    rig.says("first false command: `brightness.set`: no reply within 5s");
    // Waiting 5 s didn't use up the callback's 1 s: it goes on.
    rig.until("the second", |_| requests.borrow().len() == 2);
    let ids: Vec<_> = requests.borrow().iter().map(|(id, _)| *id).collect();
    let reply = |value: i32| Ok(json!({ "ok": true, "value": value }));
    assert!(
        !rig.broker.complete(ids[0], reply(1)),
        "nobody waits for it"
    );
    rig.linger();
    assert_eq!(rig.count("second"), 0);
    assert!(rig.broker.complete(ids[1], reply(2)));
    rig.says("second 2");
    rig.linger();
    assert_eq!(rig.count("was stopped"), 0, "{}", rig.log());
}

#[test]
fn a_late_reply_without_another_command_is_dropped_too() {
    let mut commander = Commander::default();
    let mut broker = Broker::new();
    let requests: Rc<RefCell<Vec<RequestId>>> = Rc::default();
    let asked = requests.clone();
    broker
        .register_command(
            "brightness.set",
            Box::new(move |request, _| {
                asked.borrow_mut().push(request);
                Outcome::Pending
            }),
        )
        .unwrap();
    let (reply, replies) = mpsc::channel();
    let args = json!({ "value": 1 });
    commander.send(&mut broker, "brightness.set".into(), args, reply);
    // The script gives up.
    drop(replies);
    assert!(broker.complete(requests.borrow()[0], Ok(json!({ "ok": true, "value": 1 }))));
    assert!(commander.deliver(&broker.drain_one().unwrap()));
    // The next one gets its own answer.
    let (reply, replies) = mpsc::channel();
    commander.send(&mut broker, "no.such".into(), json!({}), reply);
    assert!(commander.deliver(&broker.drain_one().unwrap()));
    assert!(replies.try_recv().unwrap().unwrap_err().contains("no.such"));
}

#[test]
fn events_that_arrive_meanwhile_come_after() {
    let mut rig = Rig::start(&format!(
        "{}\nsubscribe('ui.x', function(v) print('x ' .. v) end)",
        on_go("command('brightness.set', { value = 1 }) print('replied')")
    ));
    let requests = unanswered(&mut rig, "brightness.set");
    go(&mut rig);
    rig.until("the command", |_| requests.borrow().len() == 1);
    for x in 0..100 {
        rig.publish("ui.x", json!(x));
        rig.turn(Duration::ZERO);
    }
    rig.linger();
    assert_eq!(rig.count("x "), 0);
    let id = requests.borrow()[0].0;
    rig.broker
        .complete(id, Ok(json!({ "ok": true, "value": 1 })));
    rig.says("x 99");
    assert_eq!((rig.count("replied"), rig.count(": x ")), (1, 1));
}

#[test]
fn waiting_moves_the_time_limit_but_not_without_end() {
    let dir = Dir::new();
    let vm = Vm::new(&dir.layer(LuaKind::User, ""), &Port::detached()).unwrap();
    let ran = |waited: Duration| {
        let started = Instant::now();
        let result = vm.with_budget(
            Duration::from_millis(50),
            Duration::from_millis(300),
            |lua| {
                vm.bus.clock.pause(waited);
                lua.load("while true do end").exec()
            },
        );
        assert_eq!(result, Err(Failure::TimedOut));
        started.elapsed()
    };
    assert!(ran(Duration::ZERO) < Duration::from_millis(250));
    let long = ran(Duration::from_secs(3600));
    assert!(long >= Duration::from_millis(350) && long < Duration::from_secs(2));
}

#[test]
fn shutting_down_does_not_wait_for_a_reply() {
    let mut rig = Rig::start(&on_go("command('brightness.set', { value = 1 })"));
    let requests = unanswered(&mut rig, "brightness.set");
    go(&mut rig);
    rig.until("the command", |_| requests.borrow().len() == 1);
    let started = Instant::now();
    rig.host.shutdown(Duration::from_secs(4));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(rig.log().contains("the shell stopped waiting for it"));
}

// --- reload ------------------------------------------------------------------------------------

#[test]
fn a_script_cannot_reload_the_shell() {
    let mut rig = Rig::start(&on_go("command('shell.reload')"));
    let requests = unanswered(&mut rig, "shell.reload");
    go(&mut rig);
    rig.says("shell.lua:2: command: `shell.reload` is not available in Lua");
    assert!(requests.borrow().is_empty());
}

#[test]
fn a_reload_does_not_wait_for_a_pending_command() {
    let mut rig = Rig::start(&on_go(
        "print('raised ' .. select(2, pcall(command, 'brightness.set', { value = 1 })))
         print('raised ' .. select(2, pcall(command, 'brightness.set', { value = 2 })))",
    ));
    let requests = unanswered(&mut rig, "brightness.set");
    go(&mut rig);
    rig.until("the command", |_| requests.borrow().len() == 1);
    let started = Instant::now();
    rig.reload("error('bad')");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(rig.count("its reply was not waited for"), 1);
    assert_eq!(rig.count("so it was not sent"), 1);
    assert_eq!(requests.borrow().len(), 1);
    // The reload failed; the old file goes on and can send commands again.
    rig.host.discard();
    go(&mut rig);
    rig.until("the next command", |_| requests.borrow().len() == 2);
}

#[test]
fn a_loop_of_commands_does_not_put_a_reload_off() {
    let mut rig = Rig::start(&on_go(
        "print('looping') while true do pcall(command, 'ui.set', { key = 'n', value = 1 }) end",
    ));
    go(&mut rig);
    rig.says("looping");
    let started = Instant::now();
    rig.reload("");
    assert!(started.elapsed() < super::super::RELOAD_PATIENCE);
}

// --- rights ------------------------------------------------------------------------------------

#[test]
fn passwords_and_the_lock_are_out_of_reach_and_leave_no_trace() {
    const MARKER: &str = "hunter2-w208";
    let refused = [
        "auth.begin",
        "auth.respond",
        "auth.cancel",
        "auth.respnod",
        "polkit.respond",
        "polkit.cancel",
        "greetd.authenticate",
        "greetd.respond",
        "greetd.start",
        "session.unlock",
    ];
    let calls: String = refused
        .iter()
        .map(|channel| {
            format!("command_or_log('{channel}', {{ request_id = '1', response = '{MARKER}', value = '{MARKER}' }})\n")
        })
        .collect();
    let mut rig = Rig::start(&format!(
        "local function command_or_log(...)
           print('raised ' .. select(2, pcall(command, ...)))
         end\n{}",
        on_go(&calls)
    ));
    let handlers: Vec<_> = refused
        .iter()
        .filter(|channel| schema::is_command_channel(channel))
        .map(|channel| unanswered(&mut rig, channel))
        .collect();
    assert_eq!(handlers.len(), refused.len() - 1);
    go(&mut rig);
    rig.until("the refusals", |rig| rig.count("raised ") == refused.len());
    assert_eq!(rig.count("not available in Lua"), refused.len());
    assert!(handlers.iter().all(|requests| requests.borrow().is_empty()));
    assert!(!whole_log().contains(MARKER));
}

#[test]
fn arguments_are_never_in_an_error_about_their_shape() {
    let mut rig = Rig::start(&on_go(
        "command('ui.set', { key = 'a', value = { secret = 'marker-w208\\255' } })",
    ));
    go(&mut rig);
    rig.says("command: value.secret: the string is not valid UTF-8");
    assert!(!whole_log().contains("marker-w208"));
}

// --- values ------------------------------------------------------------------------------------

/// The arguments `command` would send for this Lua expression.
fn args(channel: &str, expression: &str) -> Result<Value, String> {
    let dir = Dir::new();
    let vm = Vm::new(&dir.layer(LuaKind::User, ""), &Port::detached()).unwrap();
    assert_eq!(vm.bus.phase.get(), Phase::Config);
    let value = vm.lua.load(format!("return {expression}")).eval().unwrap();
    arguments(channel, &value)
}

#[test]
fn arguments_become_json() {
    assert_eq!(args("shell.reload", "nil").unwrap(), json!({}));
    assert_eq!(args("shell.reload", "{}").unwrap(), json!({}));
    assert_eq!(
        args("ui.set", "{ key = 'a', value = null }").unwrap(),
        json!({ "key": "a", "value": null })
    );
    assert_eq!(
        args("ui.set", "{ key = 'a', value = { n = 6 / 2, i = math.mininteger, gone = nil, e = {}, l = { 1, null } } }").unwrap(),
        json!({ "key": "a", "value": { "n": 3, "i": i64::MIN, "e": {}, "l": [1, null] } })
    );
    // Only a list fits here.
    assert_eq!(
        args(
            "shell.surface.set_input_region",
            "{ name = 'bar', rects = {} }"
        )
        .unwrap()["rects"],
        json!([])
    );
    // A plugin takes any JSON.
    assert_eq!(args("ext.hello.greet", "'hi'").unwrap(), json!("hi"));
}

#[test]
fn arguments_without_a_json_form_are_refused() {
    for (value, error) in [
        (
            "print",
            "value.x: function values can't be part of a command's arguments",
        ),
        ("0/0", "value.x: inf and nan are not supported"),
        (
            "('x'):rep(2 << 20)",
            "value.x: too large for a command's arguments (more than 1 MiB",
        ),
    ] {
        let err = args(
            "ui.set",
            &format!("{{ key = 'a', value = {{ x = {value} }} }}"),
        )
        .unwrap_err();
        assert!(err.starts_with(error), "{err}");
    }
    // The same string many times over is as large as it looks on the wire.
    let err = args(
        "ui.set",
        "(function() local s, t = ('x'):rep(1000), {} for i = 1, 2000 do t[i] = s end return { key = 'a', value = t } end)()",
    )
    .unwrap_err();
    assert!(err.contains("too large"), "{err}");
}
