//! Tests for the SPP codec, the session state machine and its broker integration.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};

use super::codec::{CodecError, DecodeFailure, decode_line};
use super::host::{Action, CallId, CloseReason, ConnId, Consumer, StopReason};
use super::{
    Capability, Code, HostInfo, InstanceToken, Kind, Limits, Line, LineSplitter, Message,
    PluginDirs, PluginHost, PluginPackage, PluginPolicy, Provide, Visibility, key,
};
use crate::broker::{Broker, ClientId, Delivery, Outbound, TRANSIENT_QUEUE};
use crate::envelope::{Envelope, ErrorCode, MessageType};
use crate::interest::Edge;
use crate::schema::plugins::PluginKeyKind;

const REC: &str = "example/rec";
const VIEW: &str = "example/viewer";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn caps(list: &[&str]) -> Vec<Capability> {
    list.iter().map(|c| Capability::parse(c).unwrap()).collect()
}

fn info(supports: &[&str]) -> HostInfo {
    HostInfo {
        name: "splinter".into(),
        version: "0.1.0".into(),
        locale: Some("pt-BR".into()),
        supports: caps(supports).into_iter().collect(),
    }
}

fn default_info() -> HostInfo {
    info(&["system.log@1", "system.exec@1", "system.clipboard@1"])
}

fn pkg(id: &str, alias: &str) -> PluginPackage {
    PluginPackage {
        alias: alias.into(),
        id: id.into(),
        spec: 1,
        requires: caps(&["system.exec@1"]),
        optional: caps(&["system.clipboard@1"]),
        provides: vec![
            Provide {
                capability: "example.status@1".into(),
                visibility: Visibility::Public,
                sensitive: false,
                state: vec!["status".into()],
                commands: vec!["start".into()],
                events: vec!["saved".into()],
            },
            Provide {
                capability: "example.vault@1".into(),
                visibility: Visibility::Private,
                sensitive: true,
                state: vec!["secret".into()],
                commands: vec!["wipe".into()],
                events: vec!["leak".into()],
            },
        ],
        policy: PluginPolicy {
            allow: caps(&["system.exec@1", "system.clipboard@1"])
                .into_iter()
                .collect(),
        },
        dirs: PluginDirs {
            package: "/pkg".into(),
            data: "/data".into(),
            cache: "/cache".into(),
        },
    }
}

fn host() -> PluginHost {
    let mut h = PluginHost::new(default_info(), Limits::default());
    h.add_plugin(pkg(REC, "rec")).unwrap();
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    h
}

fn send(h: &mut PluginHost, c: ConnId, v: Value) {
    h.receive(c, &serde_json::to_vec(&v).unwrap(), ms(0));
}

fn msg(kind: &str, extra: Value) -> Value {
    let mut v = json!({ "v": 1, "type": kind });
    if let Value::Object(map) = extra {
        v.as_object_mut().unwrap().extend(map);
    }
    v
}

fn drain(h: &mut PluginHost, c: ConnId) -> Vec<Message> {
    std::iter::from_fn(|| h.next_outbound(c)).collect()
}

fn hello_for(p: &PluginPackage) -> Value {
    let list = |v: &Vec<Capability>| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    msg(
        "hello",
        json!({ "payload": {
            "plugin": p.id, "spec": 1,
            "requires": list(&p.requires), "optional": list(&p.optional),
        }}),
    )
}

fn hello_json(h: &PluginHost, id: &str) -> Value {
    hello_for(&h.package(id))
}

/// Opens, completes the handshake and drains `welcome`. The service is `starting`.
fn start(h: &mut PluginHost, id: &str, token: u64) -> ConnId {
    let c = h.open(id, InstanceToken(token), ms(0)).unwrap();
    let hello = hello_json(h, id);
    send(h, c, hello);
    let out = drain(h, c);
    assert_eq!(out.len(), 1, "expected only welcome, got {out:?}");
    assert_eq!(out[0].kind, Kind::Welcome);
    c
}

/// Handshake plus `ready`.
fn up(h: &mut PluginHost, id: &str, token: u64) -> ConnId {
    let c = start(h, id, token);
    send(h, c, msg("ready", json!({})));
    assert!(drain(h, c).is_empty());
    c
}

fn status(h: &PluginHost, id: &str) -> Option<Value> {
    h.read_state(&Consumer::Public, &key::bus_service_key(id))
        .unwrap()
        .cloned()
}

fn error_code(m: &Message) -> String {
    assert_eq!(m.kind, Kind::Error);
    m.payload.as_ref().unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn rec_key(local: &str) -> String {
    key::plugin_key(REC, local)
}

fn view_key(local: &str) -> String {
    key::plugin_key(VIEW, local)
}

// ---- codec and fixtures -------------------------------------------------------------------

macro_rules! fixtures {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("fixtures/", $name, ".json")))),*]
    };
}

const FIXTURES: &[(&str, &str)] = fixtures![
    "hello",
    "hello-frontend",
    "welcome",
    "reject",
    "ready",
    "stop",
    "suspend",
    "resume",
    "set",
    "set-null",
    "unset",
    "get",
    "watch",
    "unwatch",
    "value-present",
    "value-absent",
    "value-null",
    "value-crashed",
    "handle",
    "unhandle",
    "call",
    "cancel",
    "result",
    "error",
    "emit",
    "on",
    "off",
    "event",
    "event-dropped",
    "empty-containers",
];

fn fixture(name: &str) -> &'static str {
    FIXTURES.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn every_draft_sample_decodes_and_round_trips() {
    for (name, text) in FIXTURES {
        let decoded = decode_line(text.as_bytes(), 1 << 20)
            .unwrap_or_else(|e| panic!("fixture {name} failed to decode: {e:?}"));
        let again = decode_line(&decoded.encode_line(), 1 << 20).unwrap();
        assert_eq!(decoded, again, "{name}");
        let original: Value = serde_json::from_str(text).unwrap();
        let reencoded: Value = serde_json::from_slice(&decoded.encode_line()).unwrap();
        assert_eq!(original, reencoded, "{name} must keep every field");
    }
}

#[test]
fn absent_and_null_payloads_stay_distinct() {
    let absent = decode_line(fixture("value-absent").as_bytes(), 1 << 20).unwrap();
    let null = decode_line(fixture("value-null").as_bytes(), 1 << 20).unwrap();
    assert_eq!(absent.payload, None);
    assert_eq!(null.payload, Some(Value::Null));
    assert!(
        !String::from_utf8(absent.encode_line())
            .unwrap()
            .contains("payload")
    );
    assert!(
        String::from_utf8(null.encode_line())
            .unwrap()
            .contains("\"payload\":null")
    );
}

#[test]
fn empty_object_and_empty_array_stay_distinct() {
    let m = decode_line(fixture("empty-containers").as_bytes(), 1 << 20).unwrap();
    let payload = m.payload.unwrap();
    assert!(payload["object"].is_object() && payload["object"].as_object().unwrap().is_empty());
    assert!(payload["array"].is_array() && payload["array"].as_array().unwrap().is_empty());
    let line = String::from_utf8(
        Message::new(Kind::Set)
            .with_payload(Some(payload))
            .encode_line(),
    );
    let line = line.unwrap();
    assert!(line.contains("\"object\":{}") && line.contains("\"array\":[]"));
}

#[test]
fn unknown_fields_are_ignored_and_bad_envelopes_say_why() {
    let ok = br#"{"v":1,"type":"ready","future":[1,2]}"#;
    assert_eq!(decode_line(ok, 1000).unwrap().kind, Kind::Ready);
    let cases: [(&[u8], CodecError); 7] = [
        (br#"{"v":2,"type":"ready"}"#, CodecError::BadVersion),
        (br#"{"type":"ready"}"#, CodecError::BadVersion),
        (br#"{"v":1}"#, CodecError::MissingType),
        (br#"{"v":1,"type":"teleport"}"#, CodecError::UnknownType),
        (br#"[1]"#, CodecError::NotObject),
        (b"{nope", CodecError::NotJson),
        (
            br#"{"v":1,"type":"call","id":3}"#,
            CodecError::BadField("id"),
        ),
    ];
    for (line, want) in cases {
        assert_eq!(decode_line(line, 1000).unwrap_err().error, want);
    }
    let failure = decode_line(br#"{"v":1,"type":"teleport","id":"9"}"#, 1000).unwrap_err();
    assert_eq!(failure.id.as_deref(), Some("9"));
}

#[test]
fn line_limit_is_configurable_and_the_splitter_never_buffers_past_it() {
    let line = br#"{"v":1,"type":"ready"}"#;
    assert_eq!(decode_line(line, line.len()).unwrap().kind, Kind::Ready);
    assert_eq!(
        decode_line(line, line.len() - 1).unwrap_err().error,
        CodecError::TooLong
    );

    let mut s = LineSplitter::new(10);
    assert!(s.push(b"01234").is_empty());
    assert_eq!(
        s.push(b"56789\nabc"),
        vec![Line::Complete(b"0123456789".to_vec())]
    );
    // An 11-byte line is skipped as a whole, across chunks, and the next line survives.
    assert!(s.push(b"defghijklmno").is_empty());
    assert_eq!(
        s.push(b"pq\nshort\n\n"),
        vec![Line::Oversize, Line::Complete(b"short".to_vec())]
    );
    assert_eq!(s.buffered(), 0, "oversize bytes must not be retained");
}

#[test]
fn decode_errors_and_debug_never_contain_the_message() {
    let marker = "SECRET-MARKER-7f3a";
    let lines = [
        format!(r#"{{"v":1,"type":"{marker}","payload":"{marker}"}}"#),
        format!(r#"{{"v":1,"type":"set","key":"{marker}","payload":{marker}}}"#),
        format!(r#"{{"v":1,"type":"call","id":"1","key":7,"payload":"{marker}"}}"#),
    ];
    for line in lines {
        let failure = decode_line(line.as_bytes(), 1000).unwrap_err();
        assert!(!format!("{failure:?} {}", failure.error).contains(marker));
    }
    let m = Message::new(Kind::Set)
        .with_key(marker)
        .with_payload(Some(json!(marker)));
    assert!(!format!("{m:?}").contains(marker));
    let e = super::SppError {
        code: Code::Denied,
        message: "x".into(),
        data: Some(json!(marker)),
    };
    assert!(!format!("{e:?}").contains(marker));
    let _: DecodeFailure = DecodeFailure {
        error: CodecError::NotJson,
        id: None,
    };
}

// ---- identity and handshake ---------------------------------------------------------------

#[test]
fn identity_is_bound_by_the_host_and_hello_cannot_change_it() {
    let mut h = host();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    assert_eq!(h.plugin_of(c), Some(REC));
    assert_eq!(h.token_of(c), Some(InstanceToken(1)));

    // The service claims to be the other plugin: rejected, and nothing changes hands.
    let mut spoof = hello_json(&h, VIEW);
    spoof["payload"]["requires"] = json!(["system.exec@1"]);
    send(&mut h, c, spoof);
    let out = drain(&mut h, c);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].kind, Kind::Reject);
    assert_eq!(h.plugin_of(c), Some(REC));
    assert_eq!(
        h.drain_action(),
        Some(Action::Close {
            conn: c,
            reason: CloseReason::Rejected
        })
    );
    assert!(!CloseReason::Rejected.restartable());
}

#[test]
fn duplicate_ids_and_aliases_are_refused_and_active_instances_are_unique() {
    let mut h = host();
    assert_eq!(
        h.add_plugin(pkg(REC, "other")).unwrap_err(),
        super::host::AddError::DuplicateId
    );
    assert_eq!(
        h.add_plugin(pkg("example/new", "rec")).unwrap_err(),
        super::host::AddError::DuplicateAlias
    );
    for bad in ["a.b", "Rec", "", "a/b", "-x"] {
        assert_eq!(
            h.add_plugin(pkg("example/z", bad)).unwrap_err(),
            super::host::AddError::InvalidAlias,
            "alias {bad:?}"
        );
    }
    for bad in ["norslash", "a.b/c", "Up/case", "a/b/c", "/x", "x/"] {
        assert_eq!(
            h.add_plugin(pkg(bad, "zz")).unwrap_err(),
            super::host::AddError::InvalidId,
            "id {bad:?}"
        );
    }
    let mut spec2 = pkg("example/s", "s");
    spec2.spec = 2;
    assert_eq!(
        h.add_plugin(spec2).unwrap_err(),
        super::host::AddError::UnsupportedSpec
    );

    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    assert_eq!(
        h.open(REC, InstanceToken(2), ms(0)).unwrap_err(),
        super::host::OpenError::Duplicate
    );
    assert_eq!(
        h.open("example/missing", InstanceToken(2), ms(0))
            .unwrap_err(),
        super::host::OpenError::UnknownPlugin
    );
    h.disconnect(c, ms(1));
    assert!(h.open(REC, InstanceToken(2), ms(2)).is_ok());
}

#[test]
fn hello_must_come_first() {
    let mut h = host();
    for first in [
        msg("ready", json!({})),
        msg("set", json!({"key": rec_key("status"), "payload": 1})),
    ] {
        let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
        send(&mut h, c, first);
        let out = drain(&mut h, c);
        assert_eq!(out[0].kind, Kind::Reject);
        assert_eq!(
            h.drain_action(),
            Some(Action::Close {
                conn: c,
                reason: CloseReason::Protocol
            })
        );
        assert_eq!(
            h.read_state(&Consumer::Public, &rec_key("status")).unwrap(),
            None
        );
        h.disconnect(c, ms(0));
    }
    // Garbage first is the same violation.
    let c = h.open(REC, InstanceToken(3), ms(0)).unwrap();
    h.receive(c, b"not json", ms(0));
    assert_eq!(drain(&mut h, c)[0].kind, Kind::Reject);
    assert!(
        !matches!(h.drain_action(), Some(Action::Close { reason, .. }) if reason.restartable())
    );
}

#[test]
fn second_hello_and_service_to_host_only_types_are_invalid_but_not_fatal() {
    let mut h = host();
    let c = start(&mut h, REC, 1);
    for kind in ["hello", "welcome", "reject", "stop", "suspend", "resume"] {
        send(&mut h, c, msg(kind, json!({"id": "x"})));
        let out = drain(&mut h, c);
        assert_eq!(error_code(&out[0]), "invalid", "{kind}");
        assert_eq!(out[0].id.as_deref(), Some("x"));
    }
    assert!(h.drain_action().is_none());
}

#[test]
fn a_frontend_hello_on_a_service_connection_grants_nothing() {
    let mut h = host();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    h.receive(c, fixture("hello-frontend").as_bytes(), ms(0));
    let out = drain(&mut h, c);
    assert_eq!(out[0].kind, Kind::Reject);
    assert_eq!(out[0].payload.as_ref().unwrap()["code"], "denied");
    // `for` never produced private access.
    assert!(h.read_state(&Consumer::Public, &rec_key("secret")).is_err());
}

#[test]
fn hello_requests_must_match_the_package_and_be_well_formed() {
    let mut h = host();
    let base = hello_json(&h, REC);
    let mut cases = Vec::new();
    let mut extra = base.clone();
    extra["payload"]["requires"] = json!(["system.exec@1", "system.fs@1"]);
    cases.push(extra);
    let mut missing = base.clone();
    missing["payload"]["requires"] = json!([]);
    cases.push(missing);
    let mut wrong_spec = base.clone();
    wrong_spec["payload"]["spec"] = json!(2);
    cases.push(wrong_spec);
    let mut object_not_array = base.clone();
    object_not_array["payload"]["requires"] = json!({});
    cases.push(object_not_array);
    let mut bad_cap = base.clone();
    bad_cap["payload"]["optional"] = json!(["system.clipboard"]);
    cases.push(bad_cap);
    let mut no_payload = base.clone();
    no_payload.as_object_mut().unwrap().remove("payload");
    cases.push(no_payload);
    for case in cases {
        let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
        send(&mut h, c, case);
        assert_eq!(drain(&mut h, c)[0].kind, Kind::Reject);
        h.disconnect(c, ms(0));
    }
}

#[test]
fn welcome_carries_host_grants_and_context() {
    let mut h = host();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    let hello = hello_json(&h, REC);
    send(&mut h, c, hello);
    let w = drain(&mut h, c).remove(0);
    assert_eq!(
        w.payload.unwrap(),
        json!({
            "host": {"name": "splinter", "version": "0.1.0"},
            "caps": {"system.exec": 1, "system.clipboard": 1},
            "context": {
                "plugin": REC,
                "dirs": {"package": "/pkg", "data": "/data", "cache": "/cache"},
                "locale": "pt-BR",
            }
        })
    );
    assert_eq!(status(&h, REC).unwrap()["state"], "starting");
}

fn grant_host(supports: &[&str], requires: &[&str], optional: &[&str], allow: &[&str]) -> Value {
    let mut h = PluginHost::new(info(supports), Limits::default());
    let mut p = pkg(REC, "rec");
    p.requires = caps(requires);
    p.optional = caps(optional);
    p.policy.allow = caps(allow).into_iter().collect();
    h.add_plugin(p).unwrap();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    let hello = hello_json(&h, REC);
    send(&mut h, c, hello);
    drain(&mut h, c).remove(0).payload.unwrap()
}

#[test]
fn one_major_per_capability_from_requests_policy_and_host_support() {
    // Highest major common to all three.
    let w = grant_host(
        &["system.exec@1", "system.exec@2", "system.exec@3"],
        &["system.exec@1", "system.exec@2", "system.exec@3"],
        &[],
        &["system.exec@1", "system.exec@2"],
    );
    assert_eq!(w["caps"], json!({"system.exec": 2}));
    // Policy narrows to 1.
    let w = grant_host(
        &["system.exec@1", "system.exec@2"],
        &["system.exec@1", "system.exec@2"],
        &[],
        &["system.exec@1"],
    );
    assert_eq!(w["caps"], json!({"system.exec": 1}));
    // Host support narrows to 1.
    let w = grant_host(
        &["system.exec@1"],
        &["system.exec@1", "system.exec@2"],
        &[],
        &["system.exec@1", "system.exec@2"],
    );
    assert_eq!(w["caps"], json!({"system.exec": 1}));
    // A major nobody asked for is never granted, even if policy and host offer it.
    let w = grant_host(
        &["system.exec@1", "system.exec@2"],
        &["system.exec@1"],
        &[],
        &["system.exec@1", "system.exec@2"],
    );
    assert_eq!(w["caps"], json!({"system.exec": 1}));
}

#[test]
fn system_log_is_granted_without_policy() {
    let w = grant_host(&["system.log@1"], &["system.log@1"], &[], &[]);
    assert_eq!(w["caps"], json!({"system.log": 1}));
}

#[test]
fn missing_requirements_reject_with_names_and_no_restart() {
    // Host lacks it: unavailable.
    let mut h = PluginHost::new(info(&["system.log@1"]), Limits::default());
    h.add_plugin(pkg(REC, "rec")).unwrap();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    let hello = hello_json(&h, REC);
    send(&mut h, c, hello);
    let out = drain(&mut h, c);
    assert_eq!(out[0].kind, Kind::Reject);
    let payload = out[0].payload.as_ref().unwrap();
    assert_eq!(payload["code"], "unavailable");
    assert_eq!(payload["caps"], json!(["system.exec"]));
    assert_eq!(
        h.drain_action(),
        Some(Action::Close {
            conn: c,
            reason: CloseReason::Rejected
        })
    );
    assert_eq!(status(&h, REC).unwrap()["state"], "stopped");
    // The connection is closed: nothing more is accepted.
    send(&mut h, c, msg("ready", json!({})));
    assert!(h.drain_action().is_none());

    // Host has it, policy refuses: denied.
    let mut h = PluginHost::new(default_info(), Limits::default());
    let mut p = pkg(REC, "rec");
    p.policy.allow.clear();
    h.add_plugin(p).unwrap();
    let c = h.open(REC, InstanceToken(1), ms(0)).unwrap();
    let hello = hello_json(&h, REC);
    send(&mut h, c, hello);
    assert_eq!(
        drain(&mut h, c)[0].payload.as_ref().unwrap()["code"],
        "denied"
    );
}

#[test]
fn absent_optionals_are_omitted_and_the_service_still_starts() {
    let w = grant_host(
        &["system.exec@1"],
        &["system.exec@1"],
        &["system.clipboard@1", "shell.notify@1"],
        &["system.exec@1", "system.clipboard@1"],
    );
    assert_eq!(w["caps"], json!({"system.exec": 1}));
}

// ---- state, readiness, access -------------------------------------------------------------

#[test]
fn spoofed_and_wrong_namespace_writes_are_denied_and_change_nothing() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let _view = up(&mut h, VIEW, 2);
    let hostile = [
        view_key("status"),
        "shell.outputs".to_owned(),
        "system.log.write".to_owned(),
        "bus.service.example/viewer".to_owned(),
        "bus.dropped".to_owned(),
        "ext.rec.status".to_owned(),
        rec_key("config"),
        format!("plugin.{REC}"),
    ];
    for key in &hostile {
        for kind in ["set", "unset", "handle", "emit"] {
            send(
                &mut h,
                rec,
                msg(kind, json!({"id": "1", "key": key, "payload": 1})),
            );
            let out = drain(&mut h, rec);
            assert_eq!(out.len(), 1, "{kind} {key}");
            assert_eq!(error_code(&out[0]), "denied", "{kind} {key}");
        }
    }
    assert_eq!(
        h.read_state(&Consumer::Public, &view_key("status"))
            .unwrap(),
        None
    );
    assert_eq!(status(&h, VIEW).unwrap()["state"], "running");
    // The same key is fine in its owner's scope.
    send(
        &mut h,
        rec,
        msg(
            "set",
            json!({"id": "2", "key": rec_key("status"), "payload": 1}),
        ),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);
}

#[test]
fn state_set_before_ready_is_held_coalesced_and_published_once_at_ready() {
    let mut h = host();
    let mut b = Broker::new();
    let watcher = up(&mut h, VIEW, 1);
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    b.subscribe(ui, "ext.rec.status").unwrap();
    send(
        &mut h,
        watcher,
        msg("watch", json!({"id": "w", "key": rec_key("status")})),
    );
    let snap = drain(&mut h, watcher);
    assert_eq!(
        snap[0].payload, None,
        "absent before the service has published"
    );

    let rec = start(&mut h, REC, 2);
    for n in [1, 2, 3] {
        send(
            &mut h,
            rec,
            msg(
                "set",
                json!({"key": rec_key("status"), "payload": {"n": n}}),
            ),
        );
    }
    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("secret"), "payload": "s"})),
    );
    send(&mut h, rec, msg("unset", json!({"key": rec_key("secret")})));
    // The service reads its own writes; nobody else sees anything.
    send(
        &mut h,
        rec,
        msg("get", json!({"id": "g", "key": rec_key("status")})),
    );
    assert_eq!(drain(&mut h, rec)[0].payload, Some(json!({"n": 3})));
    assert_eq!(
        h.read_state(&Consumer::Public, &rec_key("status")).unwrap(),
        None
    );
    assert!(drain(&mut h, watcher).is_empty());
    h.sync(&mut b, ms(0));
    while b.drain_one().is_some() {}
    assert_ne!(status(&h, REC).unwrap()["state"], "running");

    send(&mut h, rec, msg("ready", json!({})));
    let seen = drain(&mut h, watcher);
    assert_eq!(
        seen.len(),
        1,
        "one final value, no intermediate ones: {seen:?}"
    );
    assert_eq!(seen[0].payload, Some(json!({"n": 3})));
    assert_eq!(status(&h, REC).unwrap()["state"], "running");
    h.sync(&mut b, ms(0));
    let events: Vec<_> = std::iter::from_fn(|| b.drain_one())
        .filter(|o| o.envelope.channel.as_deref() == Some("ext.rec.status"))
        .collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].envelope.payload,
        json!({"present": true, "value": {"n": 3}})
    );
}

#[test]
fn private_by_default_and_only_public_exports_reach_the_typed_bus() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    for local in ["status", "secret", "undeclared"] {
        send(
            &mut h,
            rec,
            msg("set", json!({"key": rec_key(local), "payload": local})),
        );
    }
    h.sync(&mut b, ms(0));
    assert_eq!(
        b.last_value("ext.rec.status"),
        Some(&json!({"present": true, "value": "status"}))
    );
    for hidden in ["ext.rec.secret", "ext.rec.undeclared"] {
        assert_eq!(b.last_value(hidden), None);
        let ui = b.connect();
        assert!(
            b.subscribe(ui, hidden).is_err(),
            "{hidden} must not exist on the bus"
        );
    }
    // Plugins and ordinary clients: public only. Denied whether or not the key exists.
    for who in [Consumer::Plugin(VIEW), Consumer::Public] {
        assert!(h.read_state(&who, &rec_key("status")).unwrap().is_some());
        for local in ["secret", "undeclared", "nothing", "config"] {
            assert_eq!(
                h.read_state(&who, &rec_key(local)).unwrap_err().code,
                Code::Denied,
                "{who:?} {local}"
            );
        }
    }
    // The owner and an associated frontend (host policy) see everything.
    for who in [Consumer::Plugin(REC), Consumer::Associated(REC)] {
        assert_eq!(
            h.read_state(&who, &rec_key("secret")).unwrap(),
            Some(&json!("secret"))
        );
    }
    // An unrelated plugin's service cannot get, watch or listen to private keys.
    for (kind, local) in [
        ("get", "secret"),
        ("watch", "secret"),
        ("on", "leak"),
        ("get", "config"),
    ] {
        send(
            &mut h,
            view,
            msg(kind, json!({"id": "1", "key": rec_key(local)})),
        );
        assert_eq!(
            error_code(&drain(&mut h, view)[0]),
            "denied",
            "{kind} {local}"
        );
    }
    // ...and cannot call a private command.
    send(
        &mut h,
        view,
        msg("call", json!({"id": "1", "key": rec_key("wipe")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
}

#[test]
fn unset_and_crash_make_keys_absent_for_watchers_and_are_not_null() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    b.subscribe(ui, "ext.rec.status").unwrap();
    while b.drain_one().is_some() {}
    send(
        &mut h,
        view,
        msg("watch", json!({"id": "w", "key": rec_key("status")})),
    );
    assert_eq!(drain(&mut h, view)[0].payload, None);

    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("status"), "payload": null})),
    );
    assert_eq!(drain(&mut h, view)[0].payload, Some(Value::Null));
    send(&mut h, rec, msg("unset", json!({"key": rec_key("status")})));
    let gone = drain(&mut h, view);
    assert_eq!(gone[0].payload, None, "unset is absent, not null");

    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("status"), "payload": 5})),
    );
    drain(&mut h, view);
    h.sync(&mut b, ms(0));
    while b.drain_one().is_some() {}
    h.disconnect(rec, ms(10));
    assert_eq!(drain(&mut h, view)[0].payload, None);
    h.sync(&mut b, ms(10));
    let out = b.drain_one().unwrap();
    assert_eq!(out.envelope.payload, json!({"present": false}));
}

#[test]
fn deep_equal_writes_notify_nobody_and_empty_containers_are_different_values() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(
        &mut h,
        view,
        msg("watch", json!({"id": "w", "key": rec_key("status")})),
    );
    drain(&mut h, view);
    let set = |h: &mut PluginHost, v: Value| {
        send(
            h,
            rec,
            msg("set", json!({"key": rec_key("status"), "payload": v})),
        );
        drain(h, view).len()
    };
    assert_eq!(set(&mut h, json!({"a": [1, {"b": null}]})), 1);
    assert_eq!(set(&mut h, json!({"a": [1, {"b": null}]})), 0);
    assert_eq!(set(&mut h, json!({})), 1);
    assert_eq!(set(&mut h, json!({})), 0);
    assert_eq!(set(&mut h, json!([])), 1, "{{}} to [] is a change");
    assert_eq!(set(&mut h, Value::Null), 1);
    assert_eq!(set(&mut h, Value::Null), 0);
    // set without a payload is invalid; absent needs unset.
    send(
        &mut h,
        rec,
        msg("set", json!({"id": "x", "key": rec_key("status")})),
    );
    assert_eq!(error_code(&drain(&mut h, rec)[0]), "invalid");
}

#[test]
fn get_distinguishes_absent_from_null() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    send(
        &mut h,
        rec,
        msg("get", json!({"id": "1", "key": rec_key("status")})),
    );
    let absent = drain(&mut h, rec).remove(0);
    assert_eq!(
        (absent.kind, absent.id.as_deref(), absent.payload),
        (Kind::Value, Some("1"), None)
    );
    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("status"), "payload": null})),
    );
    send(
        &mut h,
        rec,
        msg("get", json!({"id": "2", "key": rec_key("status")})),
    );
    assert_eq!(drain(&mut h, rec).remove(0).payload, Some(Value::Null));
    send(&mut h, rec, msg("get", json!({"key": rec_key("status")})));
    assert_eq!(
        error_code(&drain(&mut h, rec)[0]),
        "invalid",
        "get needs an id"
    );
}

#[test]
fn config_is_host_owned_private_and_survives_restarts() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let _view = up(&mut h, VIEW, 2);
    h.set_config(REC, Some(json!({"video": "portal"})));
    send(
        &mut h,
        rec,
        msg("get", json!({"id": "1", "key": key::config_key(REC)})),
    );
    assert_eq!(
        drain(&mut h, rec)[0].payload,
        Some(json!({"video": "portal"}))
    );
    assert!(
        h.read_state(&Consumer::Public, &key::config_key(REC))
            .is_err()
    );
    assert!(
        h.read_state(&Consumer::Plugin(VIEW), &key::config_key(REC))
            .is_err()
    );
    send(
        &mut h,
        rec,
        msg(
            "set",
            json!({"id": "2", "key": key::config_key(REC), "payload": 1}),
        ),
    );
    assert_eq!(error_code(&drain(&mut h, rec)[0]), "denied");

    h.disconnect(rec, ms(5));
    assert_eq!(
        h.read_state(&Consumer::Associated(REC), &key::config_key(REC))
            .unwrap(),
        Some(&json!({"video": "portal"}))
    );
}

// ---- availability and lifecycle -----------------------------------------------------------

#[test]
fn bus_service_status_follows_the_lifecycle_and_carries_the_crash_reason() {
    let mut h = host();
    assert_eq!(status(&h, REC), None, "no status means unknown");
    let c = h.open(REC, InstanceToken(1), ms(100)).unwrap();
    assert_eq!(
        status(&h, REC),
        Some(json!({"state": "starting", "since": 100}))
    );
    let hello = hello_json(&h, REC);
    h.receive(c, &serde_json::to_vec(&hello).unwrap(), ms(150));
    drain(&mut h, c);
    h.receive(c, br#"{"v":1,"type":"ready"}"#, ms(200));
    assert_eq!(
        status(&h, REC),
        Some(json!({"state": "running", "since": 200}))
    );

    // An exit nobody asked for is a crash, whatever the exit code.
    h.disconnect(c, ms(300));
    assert_eq!(
        status(&h, REC),
        Some(json!({"state": "crashed", "since": 300, "reason": "exit"}))
    );

    // A requested stop ends `stopped`.
    let c = up(&mut h, REC, 2);
    h.request_stop(c, StopReason::Reload, ms(400));
    assert_eq!(status(&h, REC).unwrap()["state"], "stopping");
    assert_eq!(
        drain(&mut h, c)[0].payload,
        Some(json!({"reason": "reload"}))
    );
    h.disconnect(c, ms(450));
    assert_eq!(
        status(&h, REC),
        Some(json!({"state": "stopped", "since": 450}))
    );
}

#[test]
fn a_service_that_never_sends_ready_crashes_with_start_timeout() {
    let limits = Limits {
        start_deadline: Duration::from_secs(5),
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    let c = h.open(REC, InstanceToken(1), ms(1000)).unwrap();
    assert_eq!(h.next_deadline(), Some(ms(6000)));
    h.tick(ms(5999));
    assert!(h.drain_action().is_none());
    h.tick(ms(6000));
    assert_eq!(
        status(&h, REC),
        Some(json!({"state": "crashed", "since": 6000, "reason": "start_timeout"}))
    );
    assert_eq!(
        h.drain_action(),
        Some(Action::Close {
            conn: c,
            reason: CloseReason::StartTimeout
        })
    );
    assert!(CloseReason::StartTimeout.restartable());
    assert_eq!(h.next_deadline(), None, "nothing left to wake for");
    // The supervisor kills the process; the late disconnect does not rewrite the reason.
    h.disconnect(c, ms(6100));
    assert_eq!(status(&h, REC).unwrap()["reason"], "start_timeout");
    // Running services have no start deadline.
    let c2 = up(&mut h, REC, 2);
    assert_eq!(h.next_deadline(), None);
    assert!(h.is_running(c2));
}

#[test]
fn stopping_services_refuse_new_calls_but_may_call_out_and_write() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.request_stop(rec, StopReason::Shutdown, ms(1));
    drain(&mut h, rec);
    send(
        &mut h,
        view,
        msg("call", json!({"id": "1", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "unavailable");
    send(
        &mut h,
        rec,
        msg(
            "set",
            json!({"id": "s", "key": rec_key("status"), "payload": "bye"}),
        ),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);
    // A stopped service cannot be asked twice.
    h.request_stop(rec, StopReason::Shutdown, ms(2));
    assert!(drain(&mut h, rec).is_empty());
}

#[test]
fn suspend_and_resume_reach_running_services_only() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let starting = start(&mut h, VIEW, 2);
    h.suspend_all();
    h.resume_all();
    let kinds: Vec<Kind> = drain(&mut h, rec).iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [Kind::Suspend, Kind::Resume]);
    assert!(drain(&mut h, starting).is_empty());
}

#[test]
fn instance_cleanup_is_per_token_and_a_restart_starts_empty() {
    let mut h = host();
    let view = up(&mut h, VIEW, 9);
    send(
        &mut h,
        view,
        msg("watch", json!({"id": "w", "key": rec_key("status")})),
    );
    drain(&mut h, view);

    let old = up(&mut h, REC, 1);
    send(
        &mut h,
        old,
        msg("set", json!({"key": rec_key("status"), "payload": "old"})),
    );
    send(&mut h, old, msg("handle", json!({"key": rec_key("start")})));
    assert_eq!(drain(&mut h, view)[0].payload, Some(json!("old")));
    h.disconnect(old, ms(1));
    assert_eq!(drain(&mut h, view)[0].payload, None, "watchers see absent");

    let new = up(&mut h, REC, 2);
    send(
        &mut h,
        new,
        msg("set", json!({"key": rec_key("status"), "payload": "new"})),
    );
    // The watch survived the restart: absent, then the new value.
    assert_eq!(drain(&mut h, view)[0].payload, Some(json!("new")));
    // Handlers were released with the old instance.
    send(
        &mut h,
        new,
        msg("handle", json!({"id": "h", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, new)[0].kind, Kind::Result);

    // A stale cleanup for the old token and a late line from the old connection are ignored.
    h.exited(REC, InstanceToken(1), ms(5));
    send(
        &mut h,
        old,
        msg("set", json!({"key": rec_key("status"), "payload": "ghost"})),
    );
    send(&mut h, old, msg("unset", json!({"key": rec_key("status")})));
    assert_eq!(
        h.read_state(&Consumer::Public, &rec_key("status")).unwrap(),
        Some(&json!("new"))
    );
    assert!(h.is_running(new));
    // The right token does clean up.
    h.exited(REC, InstanceToken(2), ms(6));
    assert_eq!(
        h.read_state(&Consumer::Public, &rec_key("status")).unwrap(),
        None
    );
}

#[test]
fn removing_a_plugin_needs_it_stopped_and_withdraws_its_channels() {
    let mut h = host();
    let mut b = Broker::new();
    let c = up(&mut h, REC, 1);
    h.sync(&mut b, ms(0));
    assert!(h.remove_plugin(REC).is_err());
    h.disconnect(c, ms(1));
    h.remove_plugin(REC).unwrap();
    h.sync(&mut b, ms(1));
    let ui = b.connect();
    assert!(b.subscribe(ui, "ext.rec.status").is_err());
    assert_eq!(status(&h, VIEW), None);
    assert!(
        h.add_plugin(pkg(REC, "rec")).is_ok(),
        "id and alias are free again"
    );
}

// ---- commands -----------------------------------------------------------------------------

fn call_handler(h: &mut PluginHost, caller: ConnId, handler: ConnId, id: &str) -> Message {
    send(
        h,
        caller,
        msg(
            "call",
            json!({"id": id, "key": rec_key("start"), "payload": {"o": 1}}),
        ),
    );
    let mut out = drain(h, handler);
    assert_eq!(out.len(), 1, "{out:?}");
    out.remove(0)
}

#[test]
fn commands_reach_the_owning_instance_and_the_reply_goes_back() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(
        &mut h,
        rec,
        msg("handle", json!({"id": "h", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);

    let call = call_handler(&mut h, view, rec, "a");
    assert_eq!(call.kind, Kind::Call);
    assert_eq!(call.key.as_deref(), Some(rec_key("start").as_str()));
    assert_eq!(call.payload, Some(json!({"o": 1})));
    send(
        &mut h,
        rec,
        msg("result", json!({"id": call.id, "payload": {"ok": true}})),
    );
    let reply = drain(&mut h, view);
    assert_eq!(reply.len(), 1);
    assert_eq!(
        (reply[0].kind, reply[0].id.as_deref()),
        (Kind::Result, Some("a"))
    );
    assert_eq!(reply[0].payload, Some(json!({"ok": true})));

    // An error reply keeps its code; an unreadable one becomes internal.
    let call = call_handler(&mut h, view, rec, "b");
    send(
        &mut h,
        rec,
        msg(
            "error",
            json!({"id": call.id, "payload": {"code": "not_found", "message": "m", "data": [1]}}),
        ),
    );
    let e = drain(&mut h, view).remove(0);
    assert_eq!(error_code(&e), "not_found");
    assert_eq!(e.payload.as_ref().unwrap()["data"], json!([1]));
    let call = call_handler(&mut h, view, rec, "c");
    send(
        &mut h,
        rec,
        msg("error", json!({"id": call.id, "payload": 7})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "internal");
}

#[test]
fn a_command_payload_that_is_absent_stays_absent() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    send(
        &mut h,
        view,
        msg("call", json!({"id": "a", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].payload, None);
    send(
        &mut h,
        view,
        msg(
            "call",
            json!({"id": "b", "key": rec_key("start"), "payload": null}),
        ),
    );
    assert_eq!(drain(&mut h, rec)[0].payload, Some(Value::Null));
}

#[test]
fn only_one_handler_per_key_and_only_in_the_owners_scope() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(
        &mut h,
        rec,
        msg("handle", json!({"id": "1", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);
    send(
        &mut h,
        rec,
        msg("handle", json!({"id": "2", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, rec)[0]), "conflict");
    // Another plugin cannot take the key, public or not.
    send(
        &mut h,
        view,
        msg("handle", json!({"id": "3", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
    // unhandle frees it and only for its holder.
    send(
        &mut h,
        view,
        msg("unhandle", json!({"id": "4", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
    send(
        &mut h,
        rec,
        msg("unhandle", json!({"id": "5", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);
    send(
        &mut h,
        rec,
        msg("unhandle", json!({"id": "6", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, rec)[0]), "not_found");
    send(
        &mut h,
        rec,
        msg("handle", json!({"id": "7", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Result);
}

#[test]
fn request_ids_are_scoped_to_one_connection() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    // The viewer calls the recorder with id "1"; the recorder calls itself with id "1" too.
    send(
        &mut h,
        view,
        msg(
            "call",
            json!({"id": "1", "key": rec_key("start"), "payload": "from-view"}),
        ),
    );
    send(
        &mut h,
        rec,
        msg(
            "call",
            json!({"id": "1", "key": rec_key("start"), "payload": "from-rec"}),
        ),
    );
    let incoming = drain(&mut h, rec);
    assert_eq!(incoming.len(), 2);
    assert_ne!(
        incoming[0].id, incoming[1].id,
        "host-assigned ids never collide"
    );
    // Answer in reverse order: each reply lands on its own caller under its own id.
    for call in incoming.iter().rev() {
        send(
            &mut h,
            rec,
            msg("result", json!({"id": call.id, "payload": call.payload})),
        );
    }
    let to_view = drain(&mut h, view);
    let to_rec = drain(&mut h, rec);
    assert_eq!(
        (to_view[0].id.as_deref(), to_view[0].payload.clone()),
        (Some("1"), Some(json!("from-view")))
    );
    assert_eq!(
        (to_rec[0].id.as_deref(), to_rec[0].payload.clone()),
        (Some("1"), Some(json!("from-rec")))
    );

    // Reusing an id that is still in flight on the same connection is refused, without an
    // `id` on the error so it cannot pass for the terminal reply.
    send(
        &mut h,
        view,
        msg("call", json!({"id": "9", "key": rec_key("start")})),
    );
    let first = drain(&mut h, rec).remove(0);
    send(
        &mut h,
        view,
        msg("call", json!({"id": "9", "key": rec_key("start")})),
    );
    let refused = drain(&mut h, view);
    assert_eq!(
        (refused[0].kind, refused[0].id.clone()),
        (Kind::Error, None)
    );
    assert!(
        drain(&mut h, rec).is_empty(),
        "the duplicate was not forwarded"
    );
    send(&mut h, rec, msg("result", json!({"id": first.id})));
    let done = drain(&mut h, view);
    assert_eq!(
        (done[0].kind, done[0].id.as_deref()),
        (Kind::Result, Some("9"))
    );
    // A call without an id is invalid too.
    send(&mut h, view, msg("call", json!({"key": rec_key("start")})));
    assert_eq!(drain(&mut h, view)[0].kind, Kind::Error);
}

#[test]
fn calls_before_ready_or_to_nothing_fail_instead_of_queueing() {
    let mut h = host();
    let rec = start(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    send(
        &mut h,
        view,
        msg("call", json!({"id": "1", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "unavailable");
    send(&mut h, rec, msg("ready", json!({})));
    assert!(
        drain(&mut h, rec).is_empty(),
        "the early call is never replayed"
    );
    send(
        &mut h,
        view,
        msg("call", json!({"id": "2", "key": rec_key("start")})),
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Call);
    send(
        &mut h,
        view,
        msg("call", json!({"id": "3", "key": "example/nope"})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
    send(
        &mut h,
        view,
        msg(
            "call",
            json!({"id": "4", "key": "plugin.example/ghost.run"}),
        ),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "not_found");
}

#[test]
fn the_deadline_defaults_to_30_seconds_and_a_call_can_override_it() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.tick(ms(1000));
    send(
        &mut h,
        view,
        msg("call", json!({"id": "slow", "key": rec_key("start")})),
    );
    send(
        &mut h,
        view,
        msg(
            "call",
            json!({"id": "fast", "key": rec_key("start"), "timeout_ms": 250}),
        ),
    );
    let calls = drain(&mut h, rec);
    assert_eq!(calls[1].timeout_ms, Some(250));
    assert_eq!(h.next_deadline(), Some(ms(1250)));
    h.tick(ms(1250));
    let out = drain(&mut h, view);
    assert_eq!(
        (out[0].id.as_deref(), error_code(&out[0])),
        (Some("fast"), "timeout".into())
    );
    // The handler is told to stop, best effort.
    let cancel = drain(&mut h, rec);
    assert_eq!(
        (cancel[0].kind, cancel[0].id.clone()),
        (Kind::Cancel, calls[1].id.clone())
    );
    assert_eq!(h.next_deadline(), Some(ms(31_000)));
    h.tick(ms(30_999));
    assert!(drain(&mut h, view).is_empty());
    h.tick(ms(31_000));
    assert_eq!(error_code(&drain(&mut h, view)[0]), "timeout");
    // The late results are discarded: no second terminal reply.
    for call in &calls {
        send(
            &mut h,
            rec,
            msg("result", json!({"id": call.id, "payload": 1})),
        );
    }
    assert!(drain(&mut h, view).is_empty());
    assert_eq!(h.next_deadline(), None);
}

#[test]
fn the_default_deadline_is_a_limit_not_a_constant() {
    let limits = Limits {
        command_deadline: Duration::from_secs(2),
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    send(
        &mut h,
        view,
        msg("call", json!({"id": "1", "key": rec_key("start")})),
    );
    assert_eq!(h.next_deadline(), Some(ms(2000)));
}

#[test]
fn cancel_gives_the_caller_one_cancelled_and_drops_the_late_result() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    let call = call_handler(&mut h, view, rec, "q");
    send(&mut h, view, msg("cancel", json!({"id": "q"})));
    let out = drain(&mut h, view);
    assert_eq!((out.len(), error_code(&out[0])), (1, "cancelled".into()));
    let told = drain(&mut h, rec);
    assert_eq!(
        (told[0].kind, told[0].id.clone()),
        (Kind::Cancel, call.id.clone())
    );
    // The handler finishes anyway: discarded.
    send(
        &mut h,
        rec,
        msg("result", json!({"id": call.id, "payload": "late"})),
    );
    assert!(drain(&mut h, view).is_empty());
    // Cancelling again, or something unknown, is silent.
    send(&mut h, view, msg("cancel", json!({"id": "q"})));
    send(&mut h, view, msg("cancel", json!({"id": "never"})));
    assert!(drain(&mut h, view).is_empty());
    // Cancel after the terminal reply changes nothing either.
    let call = call_handler(&mut h, view, rec, "r");
    send(
        &mut h,
        rec,
        msg("result", json!({"id": call.id, "payload": 1})),
    );
    send(&mut h, view, msg("cancel", json!({"id": "r"})));
    let out = drain(&mut h, view);
    assert_eq!((out.len(), out[0].kind), (1, Kind::Result));
    assert!(drain(&mut h, rec).is_empty());
}

#[test]
fn disconnect_fails_pending_calls_with_unavailable_and_releases_the_handler() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    let a = call_handler(&mut h, view, rec, "a");
    let _b = call_handler(&mut h, view, rec, "b");
    h.disconnect(rec, ms(7));
    let out = drain(&mut h, view);
    assert_eq!(out.len(), 2);
    for m in &out {
        assert_eq!(error_code(m), "unavailable");
    }
    let ids: BTreeSet<_> = out.iter().map(|m| m.id.clone().unwrap()).collect();
    assert_eq!(ids, BTreeSet::from(["a".to_owned(), "b".to_owned()]));
    assert_eq!(h.next_deadline(), None, "no timer survives the calls");
    // A reply from the dead instance is dropped.
    send(&mut h, rec, msg("result", json!({"id": a.id})));
    assert!(drain(&mut h, view).is_empty());
    // New calls find no handler.
    send(
        &mut h,
        view,
        msg("call", json!({"id": "c", "key": rec_key("start")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "unavailable");
}

#[test]
fn a_calling_service_that_disconnects_cancels_its_calls_at_the_handler() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    let call = call_handler(&mut h, view, rec, "a");
    h.disconnect(view, ms(1));
    let out = drain(&mut h, rec);
    assert_eq!(
        (out[0].kind, out[0].id.clone()),
        (Kind::Cancel, call.id.clone())
    );
    send(&mut h, rec, msg("result", json!({"id": call.id})));
    assert_eq!(h.next_deadline(), None);
}

#[test]
fn host_capability_calls_need_a_grant_and_are_answered_by_the_adapter() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    send(
        &mut h,
        rec,
        msg(
            "call",
            json!({"id": "1", "key": "system.exec.run", "payload": {"argv": ["true"]}}),
        ),
    );
    let Some(Action::HostCall {
        call,
        conn,
        key,
        payload,
    }) = h.drain_action()
    else {
        panic!("expected a host call");
    };
    assert_eq!(
        (conn, key.as_str(), payload),
        (rec, "system.exec.run", Some(json!({"argv": ["true"]})))
    );
    h.complete_host_call(call, Ok(Some(json!({"code": 0}))));
    let out = drain(&mut h, rec);
    assert_eq!(
        (out[0].kind, out[0].payload.clone()),
        (Kind::Result, Some(json!({"code": 0})))
    );
    h.complete_host_call(call, Ok(None));
    assert!(drain(&mut h, rec).is_empty(), "answered once");
    // Not requested, not granted: denied. Unknown ids are not host calls.
    for key in ["system.fs.read", "shell.notify.send", "system.execute.run"] {
        send(&mut h, rec, msg("call", json!({"id": "2", "key": key})));
        assert_eq!(error_code(&drain(&mut h, rec)[0]), "denied", "{key}");
    }
    assert!(h.drain_action().is_none());
    // An unanswered host call times out like any other.
    send(
        &mut h,
        rec,
        msg(
            "call",
            json!({"id": "3", "key": "system.exec.run", "timeout_ms": 10}),
        ),
    );
    let Some(Action::HostCall { call, .. }) = h.drain_action() else {
        panic!()
    };
    h.tick(ms(10));
    assert_eq!(error_code(&drain(&mut h, rec)[0]), "timeout");
    h.complete_host_call(call, Ok(None));
    assert!(drain(&mut h, rec).is_empty());
    // CallId is opaque.
    let _: Option<CallId> = None;
}

// ---- events and backpressure --------------------------------------------------------------

#[test]
fn events_reach_present_authorized_listeners_only_and_are_never_replayed() {
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(
        &mut h,
        rec,
        msg("emit", json!({"key": rec_key("saved"), "payload": 1})),
    );
    send(
        &mut h,
        view,
        msg("on", json!({"id": "o", "key": rec_key("saved")})),
    );
    assert_eq!(drain(&mut h, view)[0].kind, Kind::Result);
    assert!(drain(&mut h, view).is_empty(), "the earlier event is gone");
    send(
        &mut h,
        rec,
        msg("emit", json!({"key": rec_key("saved"), "payload": 2})),
    );
    let ev = drain(&mut h, view);
    assert_eq!(
        (ev[0].kind, ev[0].payload.clone()),
        (Kind::Event, Some(json!(2)))
    );
    send(&mut h, view, msg("off", json!({"key": rec_key("saved")})));
    send(
        &mut h,
        rec,
        msg("emit", json!({"key": rec_key("saved"), "payload": 3})),
    );
    assert!(drain(&mut h, view).is_empty());
    // Private events are not listenable by others, and others cannot emit in the owner's scope.
    send(
        &mut h,
        view,
        msg("on", json!({"id": "p", "key": rec_key("leak")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
    send(
        &mut h,
        view,
        msg("emit", json!({"id": "e", "key": rec_key("saved")})),
    );
    assert_eq!(error_code(&drain(&mut h, view)[0]), "denied");
}

#[test]
fn transient_events_bypass_the_broker_cache_and_private_ones_stay_off_the_bus() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    b.subscribe(ui, "ext-event.rec.saved").unwrap();
    for key in ["saved", "leak"] {
        send(
            &mut h,
            rec,
            msg("emit", json!({"key": rec_key(key), "payload": {"k": key}})),
        );
    }
    h.sync(&mut b, ms(0));
    let got = b.drain_one().unwrap();
    assert_eq!(got.envelope.channel.as_deref(), Some("ext-event.rec.saved"));
    assert_eq!(got.envelope.payload, json!({"k": "saved"}));
    assert!(b.drain_one().is_none());
    assert_eq!(
        b.last_value("ext-event.rec.saved"),
        None,
        "events are not retained"
    );
    let late = b.connect();
    b.subscribe(late, "ext-event.rec.saved").unwrap();
    assert!(b.drain_one().is_none(), "a late subscriber gets no replay");
}

#[test]
fn event_overflow_drops_the_oldest_and_announces_the_count() {
    let limits = Limits {
        queue: 4,
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, view, msg("on", json!({"key": rec_key("saved")})));
    for n in 0..7 {
        send(
            &mut h,
            rec,
            msg("emit", json!({"key": rec_key("saved"), "payload": n})),
        );
    }
    let out = drain(&mut h, view);
    assert_eq!(out[0].key.as_deref(), Some("bus.dropped"));
    assert_eq!(out[0].payload, Some(json!({"count": 3})));
    let kept: Vec<_> = out[1..]
        .iter()
        .map(|m| m.payload.clone().unwrap())
        .collect();
    assert_eq!(
        kept,
        [json!(3), json!(4), json!(5), json!(6)],
        "oldest were dropped, order kept"
    );
    assert!(h.drain_action().is_none());
}

#[test]
fn commands_are_never_dropped_a_service_that_cannot_keep_up_is_overloaded() {
    let limits = Limits {
        queue: 3,
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    // Events in the queue make room for a command: the event goes, the command stays.
    send(&mut h, rec, msg("on", json!({"key": rec_key("saved")})));
    for n in 0..3 {
        send(
            &mut h,
            rec,
            msg("emit", json!({"key": rec_key("saved"), "payload": n})),
        );
    }
    drain(&mut h, rec); // clear acks etc.
    for n in 0..3 {
        send(
            &mut h,
            rec,
            msg("emit", json!({"key": rec_key("saved"), "payload": n})),
        );
    }
    send(
        &mut h,
        view,
        msg("call", json!({"id": "a", "key": rec_key("start")})),
    );
    let out = drain(&mut h, rec);
    assert!(
        out.iter().any(|m| m.kind == Kind::Call),
        "the command survived"
    );
    assert!(out.iter().any(|m| m.key.as_deref() == Some("bus.dropped")));
    assert!(h.is_running(rec));

    // Commands alone overflow: fail visibly, reason overloaded, every caller told.
    let mut b = Broker::new();
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    for id in ["b", "c", "d", "e"] {
        bus_command(&mut b, ui, id, "ext.rec.start", json!(null));
        h.sync(&mut b, ms(0));
    }
    assert_eq!(status(&h, REC).unwrap()["reason"], "overloaded");
    assert_eq!(
        h.drain_action(),
        Some(Action::Close {
            conn: rec,
            reason: CloseReason::Overloaded
        })
    );
    h.sync(&mut b, ms(0));
    let replies: Vec<_> = std::iter::from_fn(|| b.drain_one()).collect();
    assert_eq!(replies.len(), 4, "every bus call got its terminal reply");
    assert!(
        replies
            .iter()
            .all(|r| r.envelope.kind == MessageType::Error)
    );
    let pending = drain(&mut h, view);
    assert_eq!(
        error_code(&pending[0]),
        "unavailable",
        "and so did the earlier call"
    );
}

#[test]
fn a_service_closed_by_its_own_ready_publishes_nothing() {
    let limits = Limits {
        queue: 3,
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    let rec = start(&mut h, REC, 1);
    // No ids, so none of these is acknowledged.
    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("status"), "payload": 1})),
    );
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    // Three snapshots fill the queue, so the `running` status can't be delivered.
    let own_status = key::bus_service_key(REC);
    for _ in 0..3 {
        send(&mut h, rec, msg("watch", json!({"key": own_status})));
    }
    send(&mut h, rec, msg("ready", json!({})));

    assert_eq!(status(&h, REC).unwrap()["reason"], "overloaded");
    let state = h.read_state(&Consumer::Public, &rec_key("status")).unwrap();
    assert_eq!(state, None, "a dead instance leaves no state");
    let mut b = Broker::new();
    let ui = b.connect();
    h.sync(&mut b, ms(0));
    bus_command(&mut b, ui, "a", "ext.rec.start", json!(null));
    assert!(b.drain_remote_call().is_none(), "its command is not routed");
}

#[test]
fn a_queue_over_its_byte_limit_overloads_the_service() {
    let limits = Limits {
        queue_bytes: 1000,
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    let rec = up(&mut h, REC, 1);
    drain(&mut h, rec);
    let set = |h: &mut PluginHost, size: usize| {
        let value = "x".repeat(size);
        let body = json!({"key": rec_key("status"), "payload": value});
        send(h, rec, msg("set", body));
    };
    send(&mut h, rec, msg("watch", json!({"key": rec_key("status")})));
    // One big value fits an empty queue, and reading it makes room again.
    drain(&mut h, rec);
    set(&mut h, 5000);
    assert_eq!(drain(&mut h, rec).len(), 1);
    for _ in 0..50 {
        set(&mut h, 600);
        set(&mut h, 10);
        assert_eq!(drain(&mut h, rec).len(), 2);
    }
    assert_eq!(status(&h, REC).unwrap()["state"], "running");
    set(&mut h, 600);
    set(&mut h, 601);
    assert_eq!(status(&h, REC).unwrap()["reason"], "overloaded");
}

#[test]
fn too_many_inflight_calls_overload_the_handler() {
    let limits = Limits {
        max_inflight: 2,
        ..Limits::default()
    };
    let mut h = PluginHost::new(default_info(), limits);
    h.add_plugin(pkg(REC, "rec")).unwrap();
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    for id in ["1", "2", "3"] {
        send(
            &mut h,
            view,
            msg("call", json!({"id": id, "key": rec_key("start")})),
        );
    }
    assert_eq!(status(&h, REC).unwrap()["reason"], "overloaded");
    let replies = drain(&mut h, view);
    assert_eq!(replies.len(), 3);
}

// ---- typed bus integration ----------------------------------------------------------------

fn bus_command(b: &mut Broker, client: ClientId, id: &str, channel: &str, payload: Value) {
    let env = Envelope {
        v: 1,
        kind: MessageType::Command,
        id: Some(id.into()),
        channel: Some(channel.into()),
        payload,
    };
    b.handle(client, env).unwrap();
}

#[test]
fn typed_bus_commands_reach_the_plugin_and_the_reply_comes_back() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    send(&mut h, rec, msg("handle", json!({"key": rec_key("wipe")})));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    bus_command(&mut b, ui, "c1", "ext.rec.start", json!({"output": "DP-1"}));
    h.sync(&mut b, ms(1));
    let call = drain(&mut h, rec).remove(0);
    assert_eq!(call.payload, Some(json!({"output": "DP-1"})));
    send(
        &mut h,
        rec,
        msg("result", json!({"id": call.id, "payload": {"ok": 1}})),
    );
    h.sync(&mut b, ms(2));
    let reply = b.drain_one().unwrap();
    assert_eq!(
        (reply.client, reply.envelope.kind),
        (ui, MessageType::Reply)
    );
    assert_eq!(reply.envelope.id.as_deref(), Some("c1"));
    assert_eq!(reply.envelope.payload, json!({"ok": 1}));

    // A private command is not on the bus at all.
    bus_command(&mut b, ui, "c2", "ext.rec.wipe", json!({}));
    let e = b.drain_one().unwrap();
    assert_eq!(e.envelope.kind, MessageType::Error);
    assert!(drain(&mut h, rec).is_empty());
}

#[test]
fn a_typed_bus_call_to_a_dead_service_fails_and_so_does_one_in_flight() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    bus_command(&mut b, ui, "c1", "ext.rec.start", json!(null));
    h.sync(&mut b, ms(1));
    drain(&mut h, rec);
    h.disconnect(rec, ms(2));
    h.sync(&mut b, ms(2));
    let out = b.drain_one().unwrap();
    assert_eq!(out.envelope.kind, MessageType::Error);
    let code = out.envelope.payload["code"].clone();
    assert_eq!(code, json!("handler_not_registered"));
    assert!(
        out.envelope.payload["message"]
            .as_str()
            .unwrap()
            .starts_with("unavailable:")
    );
    // Afterwards the channel is simply unregistered.
    bus_command(&mut b, ui, "c2", "ext.rec.start", json!(null));
    assert_eq!(b.drain_one().unwrap().envelope.kind, MessageType::Error);
    assert_eq!(h.next_deadline(), None);
}

#[test]
fn typed_bus_calls_time_out_and_can_be_cancelled() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    bus_command(&mut b, ui, "slow", "ext.rec.start", json!(1));
    let rc = b.drain_remote_call().unwrap();
    let request = rc.request;
    h.broker_call(rc, ms(0));
    let call = drain(&mut h, rec).remove(0);
    h.tick(ms(30_000));
    h.sync(&mut b, ms(30_000));
    let out = b.drain_one().unwrap();
    assert!(
        out.envelope.payload["message"]
            .as_str()
            .unwrap()
            .starts_with("timeout:")
    );
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Cancel);
    send(&mut h, rec, msg("result", json!({"id": call.id})));
    h.sync(&mut b, ms(30_001));
    assert!(b.drain_one().is_none(), "the late result is discarded");

    bus_command(&mut b, ui, "c", "ext.rec.start", json!(1));
    let rc = b.drain_remote_call().unwrap();
    let request2 = rc.request;
    h.broker_call(rc, ms(31_000));
    drain(&mut h, rec);
    h.cancel_broker_call(request2);
    h.cancel_broker_call(request);
    h.sync(&mut b, ms(31_000));
    let out = b.drain_one().unwrap();
    assert!(
        out.envelope.payload["message"]
            .as_str()
            .unwrap()
            .starts_with("cancelled:")
    );
    assert!(b.drain_one().is_none());
}

#[test]
fn a_bus_client_that_leaves_does_not_leave_a_dangling_call() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    bus_command(&mut b, ui, "c1", "ext.rec.start", json!(1));
    b.disconnect(ui);
    h.sync(&mut b, ms(1));
    assert!(
        drain(&mut h, rec).is_empty(),
        "the queued call left with its client"
    );
    bus_command_after_leave(&mut b, &mut h, rec);
}

fn bus_command_after_leave(b: &mut Broker, h: &mut PluginHost, rec: ConnId) {
    let ui = b.connect();
    bus_command(b, ui, "c1", "ext.rec.start", json!(1));
    h.sync(b, ms(2));
    let call = drain(h, rec).remove(0);
    b.disconnect(ui);
    send(h, rec, msg("result", json!({"id": call.id})));
    h.sync(b, ms(3));
    assert!(b.drain_one().is_none());
}

#[test]
fn native_identify_grants_no_authority() {
    let mut h = host();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    send(
        &mut h,
        rec,
        msg("set", json!({"key": rec_key("secret"), "payload": "s"})),
    );
    h.sync(&mut b, ms(0));

    let native = b.connect();
    let identify = Envelope::parse_str(
        r#"{"v":1,"type":"identify","id":"i","payload":{"name":"example/rec","manifest":{"provides":["*"]}}}"#,
    )
    .unwrap();
    b.handle(native, identify).unwrap();
    let out = b.drain_one().unwrap();
    assert_eq!(out.envelope.kind, MessageType::Error);
    let code: ErrorCode =
        serde_json::from_value(json!(out.envelope.payload["code"].as_str().unwrap())).unwrap();
    assert_eq!(code, ErrorCode::BadRequest);

    // It stays an ordinary client: no private channels, no handlers, no state.
    assert!(b.subscribe(native, "ext.rec.secret").is_err());
    assert!(b.subscribe(native, "ext.rec.status").is_ok());
    assert_eq!(
        h.read_state(&Consumer::Public, &rec_key("secret"))
            .unwrap_err()
            .code,
        Code::Denied
    );
    assert!(
        b.register_command(
            "ext.rec.start",
            Box::new(|_, _| crate::broker::Outcome::Pending)
        )
        .is_err()
    );
    assert!(h.drain_action().is_none());
    assert_eq!(h.plugin_of(rec), Some(REC));
}

// ---- demand hooks -------------------------------------------------------------------------

#[test]
fn watcher_edges_on_exported_channels_become_demand() {
    let mut h = host();
    let mut b = Broker::new();
    h.sync(&mut b, ms(0));
    let a = b.connect();
    let c = b.connect();
    let edges = |b: &mut Broker, h: &mut PluginHost| -> Vec<(String, Edge, Option<Edge>)> {
        std::iter::from_fn(|| b.drain_transition())
            .filter_map(|t| h.demand(&t))
            .map(|d| (d.channel, d.edge, d.plugin_edge))
            .collect()
    };
    b.subscribe(a, "ext.rec.status").unwrap();
    assert_eq!(
        edges(&mut b, &mut h),
        [("ext.rec.status".into(), Edge::First, Some(Edge::First))]
    );
    // A second watcher of the same channel and a second channel for the same plugin.
    b.subscribe(c, "ext.rec.status").unwrap();
    b.subscribe(a, "ext-event.rec.saved").unwrap();
    assert_eq!(
        edges(&mut b, &mut h),
        [("ext-event.rec.saved".into(), Edge::First, None)]
    );
    b.unsubscribe(a, "ext.rec.status").unwrap();
    assert!(edges(&mut b, &mut h).is_empty(), "c still watches status");
    // A wildcard subscription counts every exported channel, per plugin once.
    let w = b.connect();
    b.subscribe(w, "ext.viewer.*").unwrap();
    b.subscribe(w, "ext-event.viewer.*").unwrap();
    let got = edges(&mut b, &mut h);
    assert_eq!(got.len(), 2);
    assert_eq!(got.iter().filter(|g| g.2 == Some(Edge::First)).count(), 1);
    b.disconnect(w);
    let got = edges(&mut b, &mut h);
    assert_eq!(got.iter().filter(|g| g.2 == Some(Edge::Last)).count(), 1);
    b.disconnect(a);
    b.disconnect(c);
    let got = edges(&mut b, &mut h);
    assert_eq!(
        got,
        [
            ("ext-event.rec.saved".into(), Edge::Last, None),
            ("ext.rec.status".into(), Edge::Last, Some(Edge::Last)),
        ]
    );
    assert_eq!(b.watchers("ext-event.rec.saved"), 0);
}

#[test]
fn a_plugin_added_after_a_wildcard_subscription_is_counted_without_a_new_subscribe() {
    let mut h = PluginHost::new(default_info(), Limits::default());
    h.add_plugin(pkg(REC, "rec")).unwrap();
    let mut b = Broker::new();
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    b.subscribe(ui, "ext.*").unwrap();
    while b.drain_transition().is_some() {}
    h.add_plugin(pkg(VIEW, "viewer")).unwrap();
    h.sync(&mut b, ms(0));
    let firsts: Vec<_> = std::iter::from_fn(|| b.drain_transition())
        .filter_map(|t| h.demand(&t))
        .map(|d| d.plugin)
        .collect();
    assert!(firsts.iter().all(|p| p == VIEW) && !firsts.is_empty());
    b.disconnect(ui);
    assert_eq!(b.watchers("ext.viewer.status"), 0, "no count left behind");
}

#[test]
fn only_declared_namespaces_can_be_declared_on_the_broker() {
    let mut b = Broker::new();
    for bad in [
        "audio.volume",
        "shell.monitors",
        "ext",
        "Ext.a",
        "hyprland.x",
        "bus.dropped",
    ] {
        assert!(b.declare_channel(bad, false).is_err(), "{bad}");
    }
    assert!(b.declare_channel("ext.a.b", false).is_ok());
    assert!(b.declare_channel("bus.service.a", false).is_ok());
    assert!(b.register_remote_command("audio.set_volume").is_err());
    assert!(b.register_remote_command("ext.a.go").is_ok());
    assert!(b.register_remote_command("plugins.resolve").is_ok());
    assert!(b.declare_channel("ext-event.a.b", true).is_ok());
    assert!(b.declare_channel("ext-other.a.b", true).is_err());
}

#[test]
fn diagnostics_never_carry_keys_or_payloads() {
    let marker = "SECRET-MARKER-91c2";
    let mut h = host();
    let rec = up(&mut h, REC, 1);
    let view = up(&mut h, VIEW, 2);
    let hostile_key = format!("plugin.example/viewer.{marker}");
    send(
        &mut h,
        rec,
        msg(
            "set",
            json!({"id": "1", "key": hostile_key, "payload": marker}),
        ),
    );
    send(
        &mut h,
        rec,
        msg(
            "call",
            json!({"id": "2", "key": hostile_key, "payload": marker}),
        ),
    );
    send(
        &mut h,
        rec,
        msg("get", json!({"id": "3", "key": hostile_key})),
    );
    h.receive(
        rec,
        format!(r#"{{"v":1,"type":"{marker}","payload":"{marker}"}}"#).as_bytes(),
        ms(0),
    );
    h.receive(rec, format!("{{{marker}").as_bytes(), ms(0));
    let mut seen = String::new();
    for m in drain(&mut h, rec).iter().chain(drain(&mut h, view).iter()) {
        seen.push_str(&format!("{m:?}"));
        seen.push_str(&String::from_utf8(m.encode_line()).unwrap());
    }
    seen.push_str(&format!("{h:?} {:?}", h.drain_action()));
    assert!(!seen.contains(marker), "{seen}");
}

// ---- frontend bridge ----------------------------------------------------------------------

/// `rec` with one name used for every kind, and keys that are no channels.
fn bridge_pkg() -> PluginPackage {
    let mut p = pkg(REC, "rec");
    let public = &mut p.provides[0];
    public.state.extend(["sync".into(), "Timer.State".into()]);
    public.events.extend(["sync".into(), "Timer.Done".into()]);
    public
        .commands
        .extend(["sync".into(), "Timer.Start".into()]);
    p.provides[1].state.push("Vault.Key".into());
    p
}

fn bridge() -> (PluginHost, Broker) {
    let mut h = PluginHost::new(default_info(), Limits::default());
    h.add_plugin(bridge_pkg()).unwrap();
    let mut b = Broker::new();
    h.sync(&mut b, ms(0));
    (h, b)
}

fn set(h: &mut PluginHost, c: ConnId, local: &str, payload: Value) {
    send(
        h,
        c,
        msg("set", json!({"key": rec_key(local), "payload": payload})),
    );
}

fn emit(h: &mut PluginHost, c: ConnId, local: &str, payload: Value) {
    send(
        h,
        c,
        msg("emit", json!({"key": rec_key(local), "payload": payload})),
    );
}

/// What the broker has queued: channel and payload.
fn events(b: &mut Broker) -> Vec<(String, Value)> {
    std::iter::from_fn(|| b.drain_one())
        .map(|o| (o.envelope.channel.unwrap_or_default(), o.envelope.payload))
        .collect()
}

fn resolve(
    h: &mut PluginHost,
    b: &mut Broker,
    client: ClientId,
    plugin: &str,
    kind: &str,
    key: &str,
) -> Envelope {
    let args = json!({"plugin": plugin, "kind": kind, "key": key});
    bus_command(b, client, "r", "plugins.resolve", args);
    h.sync(b, ms(0));
    let reply = b.drain_one().unwrap();
    assert_eq!(reply.client, client);
    reply.envelope
}

fn present(value: Value) -> Value {
    json!({"present": true, "value": value})
}

#[test]
fn state_events_and_commands_with_one_name_do_not_mix() {
    let (mut h, mut b) = bridge();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("sync")})));
    h.sync(&mut b, ms(0));
    let (state, event) = (b.connect(), b.connect());
    b.subscribe(state, "ext.rec.sync").unwrap();
    b.subscribe(event, "ext-event.rec.sync").unwrap();
    assert_eq!(
        events(&mut b),
        [("ext.rec.sync".into(), json!({"present": false}))]
    );
    set(&mut h, rec, "sync", json!("state"));
    emit(&mut h, rec, "sync", json!("event"));
    h.sync(&mut b, ms(0));
    let got: Vec<_> = std::iter::from_fn(|| b.drain_one())
        .map(|o| (o.client, o.envelope.payload))
        .collect();
    assert_eq!(
        got,
        [(state, present(json!("state"))), (event, json!("event"))]
    );
    assert_eq!(b.last_value("ext-event.rec.sync"), None);
    bus_command(&mut b, state, "c", "ext.rec.sync", json!(1));
    h.sync(&mut b, ms(0));
    assert_eq!(drain(&mut h, rec)[0].kind, Kind::Call);
}

#[test]
fn every_kind_alias_and_key_has_a_channel_of_its_own() {
    let mut seen = std::collections::BTreeMap::new();
    let keys = [
        "a",
        "A",
        "a.b",
        "a.B",
        "A.b",
        "a-b",
        "a_b",
        "a b",
        "event.a",
        "Event.a",
        "\u{e9}",
        "x41",
        "state.x41",
        "_a",
        "a.*",
        "*",
    ];
    for alias in ["rec", "rec-2", "event", "state"] {
        for key in keys {
            for kind in [
                PluginKeyKind::State,
                PluginKeyKind::Event,
                PluginKeyKind::Command,
            ] {
                let channel = key::export_channel(kind, alias, key);
                assert!(crate::channel::is_valid_channel(&channel), "{channel}");
                assert!(crate::channel::is_plugin_channel(&channel), "{channel}");
                // Commands are told apart from state by the envelope's type.
                let command = kind == PluginKeyKind::Command;
                let old = seen.insert((command, channel), (kind, alias, key));
                assert_eq!(old, None, "{kind:?} {alias} {key}");
            }
        }
    }
}

#[test]
fn keys_that_are_not_channels_are_reached_through_a_resolve_request() {
    let mut h = PluginHost::new(default_info(), Limits::default());
    let registered = h.add_plugin(bridge_pkg()).unwrap();
    assert_eq!(
        registered.unprojected,
        ["Timer.State", "Timer.Done", "Timer.Start"]
    );
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(
        &mut h,
        rec,
        msg("handle", json!({"key": rec_key("Timer.Start")})),
    );
    set(&mut h, rec, "Timer.State", json!(7));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    let mut channel = |kind, key| {
        let reply = resolve(&mut h, &mut b, ui, "rec", kind, key);
        assert_eq!(reply.kind, MessageType::Reply);
        reply.payload["channel"].as_str().unwrap().to_owned()
    };
    assert_eq!(channel("state", "status"), "ext.rec.status");
    assert_eq!(channel("event", "saved"), "ext-event.rec.saved");
    let state = channel("state", "Timer.State");
    let done = channel("event", "Timer.Done");
    let start = channel("command", "Timer.Start");

    b.subscribe(ui, &state).unwrap();
    b.subscribe(ui, &done).unwrap();
    assert_eq!(events(&mut b), [(state, present(json!(7)))]);
    emit(&mut h, rec, "Timer.Done", json!("ding"));
    bus_command(&mut b, ui, "c", &start, json!({"s": 60}));
    h.sync(&mut b, ms(0));
    assert_eq!(events(&mut b), [(done, json!("ding"))]);
    let call = drain(&mut h, rec).remove(0);
    assert_eq!(call.key, Some(rec_key("Timer.Start")));
    assert_eq!(call.payload, Some(json!({"s": 60})));
    send(&mut h, rec, msg("result", json!({"id": call.id})));
    h.sync(&mut b, ms(0));
    assert_eq!(b.drain_one().unwrap().envelope.kind, MessageType::Reply);
}

#[test]
fn private_keys_are_refused_before_anything_reaches_the_service() {
    let (mut h, mut b) = bridge();
    let rec = up(&mut h, REC, 1);
    for local in ["wipe", "sync"] {
        send(&mut h, rec, msg("handle", json!({"key": rec_key(local)})));
    }
    let ui = b.connect();
    // Subscribed before anything private is written, with every wildcard there is.
    for pattern in ["ext.*", "ext.rec.*", "ext-event.*", "ext-key.*", "bus.*"] {
        b.subscribe(ui, pattern).unwrap();
    }
    for local in ["secret", "Vault.Key", "undeclared"] {
        set(&mut h, rec, local, json!("PRIVATE"));
    }
    emit(&mut h, rec, "leak", json!("PRIVATE"));
    h.set_config(REC, Some(json!("PRIVATE")));
    h.sync(&mut b, ms(0));
    let late = b.connect();
    b.subscribe(late, "ext.*").unwrap();
    b.subscribe(late, "ext-key.*").unwrap();
    let seen = events(&mut b);
    assert!(!seen.is_empty());
    assert!(
        !format!("{seen:?}").contains("PRIVATE"),
        "live or replayed: {seen:?}"
    );

    // By name: no difference between a private key and one that doesn't exist.
    for (kind, key) in [
        ("state", "secret"),
        ("state", "Vault.Key"),
        ("state", "config"),
        ("state", "nothing"),
        ("event", "leak"),
        ("command", "wipe"),
        // Public, but as another kind.
        ("event", "status"),
        ("command", "saved"),
    ] {
        let e = resolve(&mut h, &mut b, ui, "rec", kind, key);
        assert_eq!(e.kind, MessageType::Error, "{kind} {key}");
        assert_eq!(e.payload["message"], json!("denied: access denied"));
    }
    let unknown = resolve(&mut h, &mut b, ui, "nobody", "state", "a");
    assert_eq!(
        unknown.payload["message"],
        json!("not_found: no such plugin")
    );
    for (kind, local) in [
        (PluginKeyKind::State, "secret"),
        (PluginKeyKind::State, "Vault.Key"),
        (PluginKeyKind::Event, "leak"),
    ] {
        let channel = key::export_channel(kind, "rec", local);
        assert!(b.subscribe(ui, &channel).is_err(), "{channel}");
    }
    let wipe = key::export_channel(PluginKeyKind::Command, "rec", "wipe");
    bus_command(&mut b, ui, "w", &wipe, json!(1));
    h.sync(&mut b, ms(0));
    assert_eq!(b.drain_one().unwrap().envelope.kind, MessageType::Error);
    assert!(drain(&mut h, rec).is_empty(), "nothing was dispatched");
}

#[test]
fn clients_cannot_write_state_emit_events_or_register_handlers() {
    let (mut h, mut b) = bridge();
    let rec = up(&mut h, REC, 1);
    set(&mut h, rec, "status", json!("mine"));
    h.sync(&mut b, ms(0));
    let (ui, other) = (b.connect(), b.connect());
    b.subscribe(other, "ext.*").unwrap();
    b.subscribe(other, "ext-event.*").unwrap();
    events(&mut b);
    for (kind, channel) in [
        ("event", "ext.rec.status"),
        ("event", "ext-event.rec.saved"),
        ("reply", "ext.rec.start"),
    ] {
        let forged = json!({"type": kind, "id": "1", "channel": channel, "payload": "forged"});
        b.handle(ui, serde_json::from_value(forged).unwrap())
            .unwrap();
        let answer = b.drain_one().unwrap();
        assert_eq!(
            (answer.client, answer.envelope.kind),
            (ui, MessageType::Error)
        );
    }
    // SPP's own message types don't exist on the native bus.
    for kind in ["set", "handle", "emit", "hello"] {
        assert!(serde_json::from_value::<Envelope>(json!({"type": kind})).is_err());
    }
    // Asking for access grants none, whatever the client says it is for.
    let hello = json!({"type": "identify", "id": "i", "payload": {"role": "frontend", "for": REC}});
    b.handle(ui, serde_json::from_value(hello).unwrap())
        .unwrap();
    assert_eq!(b.drain_one().unwrap().envelope.kind, MessageType::Error);
    let denied = resolve(&mut h, &mut b, ui, "rec", "state", "secret");
    assert_eq!(denied.kind, MessageType::Error);
    assert!(events(&mut b).is_empty(), "nobody saw a forged event");
    assert_eq!(
        b.last_value("ext.rec.status"),
        Some(&present(json!("mine")))
    );
}

#[test]
fn a_watch_survives_restarts_and_a_replaced_package() {
    let (mut h, mut b) = bridge();
    let ui = b.connect();
    let odd = key::export_channel(PluginKeyKind::State, "rec", "Timer.State");
    b.subscribe(ui, "ext.rec.status").unwrap();
    b.subscribe(ui, &odd).unwrap();
    let absent = json!({"present": false});
    assert_eq!(
        events(&mut b),
        [
            ("ext.rec.status".into(), absent.clone()),
            (odd.clone(), absent.clone())
        ]
    );
    for token in 1..=2 {
        let rec = up(&mut h, REC, token);
        set(&mut h, rec, "status", json!(null));
        set(&mut h, rec, "status", json!(null));
        set(&mut h, rec, "Timer.State", json!({}));
        h.disconnect(rec, ms(1));
        h.sync(&mut b, ms(1));
        let seen = events(&mut b);
        let of = |channel: &str| -> Vec<Value> {
            seen.iter()
                .filter(|(c, _)| c == channel)
                .map(|(_, p)| p.clone())
                .collect()
        };
        assert_eq!(
            of("ext.rec.status"),
            [present(json!(null)), absent.clone()],
            "deep-equal writes are sent once"
        );
        assert_eq!(of(&odd), [present(json!({})), absent.clone()]);
    }
    // The same client goes on watching when the package itself is replaced.
    h.remove_plugin(REC).unwrap();
    h.add_plugin(bridge_pkg()).unwrap();
    let rec = up(&mut h, REC, 3);
    set(&mut h, rec, "status", json!(9));
    h.sync(&mut b, ms(2));
    let last = events(&mut b).pop().unwrap();
    assert_eq!(last, ("ext.rec.status".into(), present(json!(9))));
    assert_eq!(b.watchers("ext.rec.status"), 1);
}

#[test]
fn an_overflowing_client_loses_the_oldest_events_and_is_told_how_many() {
    let (mut h, mut b) = bridge();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key("start")})));
    h.sync(&mut b, ms(0));
    let (ui, bystander) = (b.connect(), b.connect());
    b.subscribe(ui, "ext-event.rec.*").unwrap();
    b.subscribe(ui, "ext.rec.status").unwrap();
    b.subscribe(bystander, "ext.rec.status").unwrap();
    events(&mut b);

    let extra = 5;
    set(&mut h, rec, "status", json!("before"));
    emit(&mut h, rec, "saved", json!(0));
    bus_command(&mut b, ui, "c", "ext.rec.start", json!(1));
    h.sync(&mut b, ms(0));
    let call = drain(&mut h, rec).remove(0);
    send(&mut h, rec, msg("result", json!({"id": call.id})));
    for n in 1..TRANSIENT_QUEUE + extra {
        emit(&mut h, rec, "saved", json!(n));
    }
    set(&mut h, rec, "status", json!("after"));
    h.sync(&mut b, ms(0));

    let got: Vec<Outbound> = std::iter::from_fn(|| b.drain_one()).collect();
    let (mine, others): (Vec<_>, Vec<_>) = got.into_iter().partition(|o| o.client == ui);
    assert_eq!(others.len(), 2, "state only, and no notice");
    // State, the notice where the first event was, the reply, the events that are left, state.
    assert_eq!(mine[0].envelope.payload, present(json!("before")));
    assert_eq!(mine[1].envelope.channel.as_deref(), Some("bus.dropped"));
    assert_eq!(mine[1].envelope.payload, json!({"count": extra}));
    assert_eq!(mine[1].delivery, Delivery::Dropped(extra as u64));
    assert_eq!(mine[2].envelope.kind, MessageType::Reply);
    assert_eq!(mine[3].envelope.payload, json!(extra));
    assert_eq!(mine.len(), 4 + TRANSIENT_QUEUE);
    assert_eq!(
        mine.last().unwrap().envelope.payload,
        present(json!("after"))
    );

    // The count starts over once the queue has drained.
    emit(&mut h, rec, "saved", json!("next"));
    h.sync(&mut b, ms(0));
    assert_eq!(
        events(&mut b),
        [("ext-event.rec.saved".into(), json!("next"))]
    );
}

#[test]
fn state_and_builtin_events_are_never_dropped_for_a_slow_client() {
    let (mut h, mut b) = bridge();
    let rec = up(&mut h, REC, 1);
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    b.subscribe(ui, "ext.rec.status").unwrap();
    b.subscribe(ui, "dev.changed").unwrap();
    events(&mut b);
    let sent = TRANSIENT_QUEUE + 10;
    for n in 0..sent {
        set(&mut h, rec, "status", json!(n));
        b.publish("dev.changed", json!({"paths": []})).unwrap();
    }
    h.sync(&mut b, ms(0));
    let got: Vec<Outbound> = std::iter::from_fn(|| b.drain_one()).collect();
    assert_eq!(got.len(), 2 * sent);
    assert!(got.iter().all(|o| o.delivery == Delivery::Reliable));
}

#[test]
fn demand_names_the_kind_and_covers_resolved_channels() {
    let (mut h, mut b) = bridge();
    let ui = b.connect();
    let odd = key::export_channel(PluginKeyKind::Event, "rec", "Timer.Done");
    b.subscribe(ui, &odd).unwrap();
    b.subscribe(ui, "ext.rec.sync").unwrap();
    b.disconnect(ui);
    let edges: Vec<_> = std::iter::from_fn(|| b.drain_transition())
        .filter_map(|t| h.demand(&t))
        .map(|d| (d.kind, d.key, d.edge, d.plugin_edge))
        .collect();
    let (state, event) = (PluginKeyKind::State, PluginKeyKind::Event);
    assert_eq!(
        edges,
        [
            (event, "Timer.Done".into(), Edge::First, Some(Edge::First)),
            (state, "sync".into(), Edge::First, None),
            (event, "Timer.Done".into(), Edge::Last, None),
            (state, "sync".into(), Edge::Last, Some(Edge::Last)),
        ]
    );
}

#[test]
fn bridge_diagnostics_never_carry_plugin_keys_or_payloads() {
    // Valid as a channel segment, so it goes the direct way too.
    let marker = "synthetic-marker-7f3a";
    let odd = format!("Odd.{marker}");
    let mut p = pkg(REC, "rec");
    let public = &mut p.provides[0];
    public.sensitive = true;
    for keys in [&mut public.state, &mut public.events, &mut public.commands] {
        keys.extend([marker.to_owned(), odd.clone()]);
    }
    let mut h = PluginHost::new(default_info(), Limits::default());
    h.add_plugin(p).unwrap();
    let mut b = Broker::new();
    let rec = up(&mut h, REC, 1);
    send(&mut h, rec, msg("handle", json!({"key": rec_key(marker)})));
    h.sync(&mut b, ms(0));
    let ui = b.connect();
    let mut seen = String::new();
    let mut note = |text: String| seen.push_str(&text);

    b.subscribe(ui, &format!("ext.rec.{marker}")).unwrap();
    b.subscribe(ui, &format!("ext-event.rec.{marker}")).unwrap();
    for local in [marker, odd.as_str()] {
        set(&mut h, rec, local, json!(marker));
        emit(&mut h, rec, local, json!(marker));
    }
    let args = json!({"plugin": "rec", "kind": "state", "key": odd});
    let resolve =
        json!({"type": "command", "id": "r", "channel": "plugins.resolve", "payload": args});
    let resolve: Envelope = serde_json::from_value(resolve).unwrap();
    note(format!("{resolve:?}"));
    bus_command(&mut b, ui, "c", &format!("ext.rec.{marker}"), json!(marker));
    let call = b.drain_remote_call().unwrap();
    note(format!("{call:?}"));
    h.broker_call(call, ms(0));
    h.sync(&mut b, ms(0));
    note(format!("{b:?} {h:?}"));
    while let Some(transition) = b.drain_transition() {
        note(format!("{transition:?} {:?}", h.demand(&transition)));
    }
    let mut delivered = 0;
    while let Some(out) = b.drain_one() {
        delivered += usize::from(out.envelope.encode_string().unwrap().contains(marker));
        note(format!("{out:?}"));
    }
    assert!(delivered >= 2, "the client itself gets everything");

    // What the transports log when a request can't be answered.
    for pattern in [
        format!("ext.nobody.{marker}"),
        format!("ext-event.rec.{marker}.x"),
        format!("ext-key.rec.state.{marker}"),
    ] {
        for kind in ["subscribe", "command"] {
            let request = json!({"type": kind, "channel": pattern, "payload": marker});
            let refused = b
                .handle(ui, serde_json::from_value(request).unwrap())
                .unwrap_err();
            note(refused.message);
        }
        note(
            b.declare_channel(&format!("{pattern}.*"), true)
                .unwrap_err()
                .message,
        );
        note(b.publish(&pattern, json!(marker)).unwrap_err().message);
    }
    for line in [
        format!(r#"{{"type":"{marker}"}}"#),
        format!(r#"{{"type":"event","{marker}":1}}"#),
        format!(r#"{{"v":"{marker}","type":"event"}}"#),
        format!("{{{marker}"),
    ] {
        let e = serde_json::from_str::<Envelope>(&line).unwrap_err();
        note(crate::envelope::describe_json_error(&e));
    }
    assert!(!seen.contains(marker), "{seen}");
}

/// Envelopes as the SDK gets them, taken from the real host and broker. The SDK's tests replay
/// them (`packages/sdk/test/plugin.test.ts`).
#[test]
fn the_sdk_fixture_is_what_the_bridge_sends() {
    let (mut h, mut b) = bridge();
    let ui = b.connect();
    let odd = key::export_channel(PluginKeyKind::State, "rec", "Timer.State");
    let mut steps = serde_json::Map::new();
    let mut record = |name: &str, b: &mut Broker| {
        let sent: Vec<Value> = std::iter::from_fn(|| b.drain_one())
            .take(3)
            .map(|o| serde_json::from_str(&o.envelope.encode_string().unwrap()).unwrap())
            .collect();
        while b.drain_one().is_some() {}
        assert!(steps.insert(name.into(), sent.into()).is_none(), "{name}");
    };
    let start = |h: &mut PluginHost, token, at| {
        let rec = h.open(REC, InstanceToken(token), ms(at)).unwrap();
        let hello = hello_json(h, REC);
        send(h, rec, hello);
        send(h, rec, msg("handle", json!({"key": rec_key("start")})));
        rec
    };
    let ready = |h: &mut PluginHost, rec, value| {
        set(h, rec, "status", value);
        send(h, rec, msg("ready", json!({})));
        drain(h, rec);
    };

    b.subscribe(ui, "ext.rec.status").unwrap();
    b.subscribe(ui, "ext-event.rec.saved").unwrap();
    record("absent", &mut b);
    b.subscribe(ui, "bus.service.rec").unwrap();
    bus_command(&mut b, ui, "cmd-1", "ext.rec.start", json!(null));
    record("call_not_running", &mut b);

    let rec = start(&mut h, 1, 10);
    h.sync(&mut b, ms(10));
    record("service_starting", &mut b);
    ready(&mut h, rec, json!(null));
    h.sync(&mut b, ms(20));
    record("ready_with_null", &mut b);
    set(&mut h, rec, "status", json!({"text": "hello"}));
    h.sync(&mut b, ms(20));
    record("value", &mut b);
    emit(&mut h, rec, "saved", json!({"n": 1}));
    h.sync(&mut b, ms(20));
    record("event", &mut b);
    let late = b.connect();
    b.subscribe(late, "ext.rec.status").unwrap();
    b.subscribe(late, "ext-event.rec.saved").unwrap();
    record("late_subscriber", &mut b);
    b.disconnect(late);

    let outcomes = [
        ("call_ok", "result", json!({"payload": {"ok": 1}})),
        (
            "call_failed",
            "error",
            json!({"payload": {"code": "conflict", "message": "already: started"}}),
        ),
    ];
    for (name, kind, extra) in outcomes {
        bus_command(&mut b, ui, "cmd-1", "ext.rec.start", json!(1));
        h.sync(&mut b, ms(20));
        let call = drain(&mut h, rec).remove(0);
        let mut answer = msg(kind, extra);
        answer["id"] = json!(call.id);
        send(&mut h, rec, answer);
        h.sync(&mut b, ms(20));
        record(name, &mut b);
    }
    bus_command(&mut b, ui, "cmd-1", "ext.rec.start", json!(1));
    h.sync(&mut b, ms(20));
    h.tick(ms(40_000));
    h.sync(&mut b, ms(40_000));
    record("call_timeout", &mut b);

    for (name, key) in [("resolve_ok", "Timer.State"), ("resolve_denied", "secret")] {
        let args = json!({"plugin": "rec", "kind": "state", "key": key});
        bus_command(&mut b, ui, "cmd-1", "plugins.resolve", args);
        h.sync(&mut b, ms(40_000));
        record(name, &mut b);
    }
    set(&mut h, rec, "Timer.State", json!(60));
    h.sync(&mut b, ms(40_000));
    b.subscribe(ui, &odd).unwrap();
    record("resolved_value", &mut b);

    for n in 0..TRANSIENT_QUEUE + 2 {
        emit(&mut h, rec, "saved", json!({"n": n}));
    }
    h.sync(&mut b, ms(40_000));
    record("dropped", &mut b);

    h.disconnect(rec, ms(50_000));
    h.sync(&mut b, ms(50_000));
    record("crashed", &mut b);
    let rec = start(&mut h, 2, 51_000);
    ready(&mut h, rec, json!({"text": "again"}));
    h.sync(&mut b, ms(51_000));
    record("restarted", &mut b);

    // Which keys the SDK may turn into a channel itself.
    let channels: Vec<Value> = [
        "status",
        "timer.state",
        "a-b_2",
        "Timer.State",
        "_a",
        "a..b",
        "a.*",
    ]
    .into_iter()
    .flat_map(|key| {
        [PluginKeyKind::State, PluginKeyKind::Event, PluginKeyKind::Command].map(|kind| {
                json!({"kind": kind, "key": key, "channel": key::export_channel(kind, "rec", key)})
            })
    })
    .collect();
    let fixture = json!({
        "about": "Generated by the_sdk_fixture_is_what_the_bridge_sends in crates/splinter-ipc. Update with UPDATE_FIXTURES=1.",
        "channels": channels,
        "steps": steps,
    });
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/sdk/test/plugin-bridge.json"
    );
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        let mut text = serde_json::to_string_pretty(&fixture).unwrap();
        text.push('\n');
        std::fs::write(path, text).unwrap();
    }
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(
        saved == fixture,
        "stale: run UPDATE_FIXTURES=1 cargo test -p splinter-ipc sdk_fixture"
    );
}
