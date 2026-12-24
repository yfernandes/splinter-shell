//! The `org.freedesktop.Notifications` 1.2 server object, and what it takes from a call.
//!
//! The object only decodes and caps what apps send, hands it to the service task over a channel
//! and waits for an id: the store, the timers and the images live in [`super`], in one task, so
//! notifications keep their order. Everything an app controls is bounded here, before it is kept:
//! text, the number of actions, and the size of an image. Pixel data stays inside the process: an
//! image goes to the icon cache and only its path is published.
//!
//! The message is decoded by zbus before any of this runs, and zbus holds a byte array as one
//! variant per byte, so an `image-data` far over the cap costs memory for a moment (about 14 times
//! its size) before it is dropped here. The bus's own message limit is the bound.
//!
//! Not served, because the payload can't carry them: markup in the body (it is passed on as plain
//! text), `urgency` (it only decides whether a default timeout means never, see
//! [`Parsed::critical`]), `resident`, `transient`, `category`, `sound-*` and `x`/`y`.

use std::collections::HashMap;
use std::time::Duration;

use splinter_ipc::schema::notifications::NotificationImage;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use zbus::message::Header;
use zbus::names::{BusName, OwnedUniqueName};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo, interface};
use zbus::{OwnedVariant, Variant};

use super::reducer::IncomingNotification;
use crate::icons::pixmap::MAX_DIMENSION;

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";

/// What this server can really do with the payload: buttons, a body as plain text, and a static
/// image. Not `body-markup`, `persistence`, `sound` or `action-icons`.
pub const CAPABILITIES: [&str; 3] = ["actions", "body", "icon-static"];

pub const MAX_APP_NAME: usize = 256;
pub const MAX_SUMMARY: usize = 1024;
pub const MAX_BODY: usize = 8192;
/// Long enough for any path.
pub const MAX_ICON: usize = 4096;
pub const MAX_ACTIONS: usize = 8;
pub const MAX_ACTION_KEY: usize = 128;
pub const MAX_ACTION_LABEL: usize = 256;
/// Bytes of one `image-data` hint: a square at the largest side the pixmap writer accepts, in RGBA.
pub const MAX_IMAGE_BYTES: usize = MAX_DIMENSION as usize * MAX_DIMENSION as usize * 4;

/// Requests waiting for the service task. A flood waits here instead of growing a queue.
pub const QUEUE: usize = 64;
/// How long a call waits for the service task before it fails.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// A raw `image-data` hint, `(iiibiiay)`, copied out of the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawImage {
    pub width: i32,
    pub height: i32,
    pub rowstride: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub channels: i32,
    pub data: Vec<u8>,
}

/// A place a notification's picture may come from, best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Candidate {
    Data(RawImage),
    /// A path, a `file://` URI or an icon name.
    Path(String),
}

/// A `Notify` call after decoding and capping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub incoming: IncomingNotification,
    pub candidates: Vec<Candidate>,
    /// `urgency` was critical. A critical notification with the server's default timeout is kept
    /// until it is closed: the payload has no urgency field, so `expire_timeout_ms: 0` is how the
    /// shell learns that it should stay.
    pub critical: bool,
}

/// What the object asks of the service task.
pub enum Request {
    Notify {
        sender: Option<OwnedUniqueName>,
        parsed: Box<Parsed>,
        reply: oneshot::Sender<Result<u32, String>>,
    },
    Close {
        id: u32,
        reply: oneshot::Sender<Result<(), String>>,
    },
}

/// The served object. It only forwards.
pub struct Server {
    requests: mpsc::Sender<Request>,
}

impl Server {
    pub fn new(requests: mpsc::Sender<Request>) -> Self {
        Self { requests }
    }

    async fn ask<T>(
        &self,
        request: Request,
        answer: oneshot::Receiver<Result<T, String>>,
    ) -> fdo::Result<T> {
        let gone = || fdo::Error::Failed("the notification service is not running".to_owned());
        match timeout(CALL_TIMEOUT, self.requests.send(request)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err(gone()),
            Err(_) => {
                return Err(fdo::Error::Timeout(
                    "the notification service is busy".into(),
                ));
            }
        }
        match timeout(CALL_TIMEOUT, answer).await {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(message))) => Err(fdo::Error::Failed(message)),
            Ok(Err(_)) => Err(gone()),
            Err(_) => Err(fdo::Error::Timeout(
                "the notification service did not answer".into(),
            )),
        }
    }
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        CAPABILITIES.to_vec()
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> fdo::Result<u32> {
        let parsed = parse_notify(
            app_name,
            replaces_id,
            app_icon,
            summary,
            body,
            &actions,
            &hints,
            expire_timeout,
        );
        let (reply, answer) = oneshot::channel();
        let request = Request::Notify {
            sender: header.sender().map(|name| name.to_owned().into()),
            parsed: Box::new(parsed),
            reply,
        };
        self.ask(request, answer).await
    }

    async fn close_notification(&self, id: u32) -> fdo::Result<()> {
        let (reply, answer) = oneshot::channel();
        self.ask(Request::Close { id, reply }, answer).await
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "splinter".to_owned(),
            "splinter".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
            "1.2".to_owned(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: String,
    ) -> zbus::Result<()>;
}

/// Sends `NotificationClosed` to `to` only. Signals are never broadcast: another app's
/// notification ids are none of an app's business.
pub async fn emit_closed(
    conn: &Connection,
    to: &OwnedUniqueName,
    id: u32,
    reason: u32,
) -> zbus::Result<()> {
    let emitter = emitter_to(conn, to)?;
    Server::notification_closed(&emitter, id, reason).await
}

/// Sends `ActionInvoked` to `to` only.
pub async fn emit_action(
    conn: &Connection,
    to: &OwnedUniqueName,
    id: u32,
    action_key: &str,
) -> zbus::Result<()> {
    let emitter = emitter_to(conn, to)?;
    Server::action_invoked(&emitter, id, action_key.to_owned()).await
}

fn emitter_to(conn: &Connection, to: &OwnedUniqueName) -> zbus::Result<SignalEmitter<'static>> {
    Ok(SignalEmitter::new(conn, PATH)?
        .set_destination(BusName::Unique(to.inner().clone()))
        .into_owned())
}

/// Cuts `text` to at most `max` bytes, at a character boundary.
pub fn clip(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// Decodes and caps one `Notify` call.
#[allow(clippy::too_many_arguments)]
pub fn parse_notify(
    app_name: String,
    replaces_id: u32,
    app_icon: String,
    summary: String,
    body: String,
    actions: &[String],
    hints: &HashMap<String, OwnedVariant>,
    expire_timeout: i32,
) -> Parsed {
    let app_icon = clip(app_icon, MAX_ICON);
    let candidates = candidates(hints, app_icon.is_empty());
    Parsed {
        incoming: IncomingNotification {
            app_name: clip(app_name, MAX_APP_NAME),
            replaces_id,
            app_icon,
            summary: clip(summary, MAX_SUMMARY),
            body: clip(body, MAX_BODY),
            actions: cap_actions(actions),
            image: None,
            expire_timeout_ms: i64::from(expire_timeout),
        },
        candidates,
        critical: matches!(hints.get("urgency").map(|v| &**v), Some(Variant::U8(2))),
    }
}

/// Keeps the first [`MAX_ACTIONS`] complete pairs that have a key, each part clipped.
fn cap_actions(raw: &[String]) -> Vec<String> {
    raw.as_chunks::<2>()
        .0
        .iter()
        .filter(|pair| !pair[0].is_empty())
        .take(MAX_ACTIONS)
        .flat_map(|pair| {
            [
                clip(pair[0].clone(), MAX_ACTION_KEY),
                clip(pair[1].clone(), MAX_ACTION_LABEL),
            ]
        })
        .collect()
}

/// The picture hints in the order of the specification: `image-data`, `image-path`, then the
/// application icon (which is not a hint), then the deprecated `icon_data`. The underscore
/// spellings are the 1.1 names of the first two.
fn candidates(hints: &HashMap<String, OwnedVariant>, no_app_icon: bool) -> Vec<Candidate> {
    let mut found = Vec::new();
    for key in ["image-data", "image_data"] {
        if let Some(raw) = hints.get(key).and_then(|v| raw_image(v)) {
            found.push(Candidate::Data(raw));
        }
    }
    for key in ["image-path", "image_path"] {
        if let Some(Variant::Str(path)) = hints.get(key).map(|v| &**v)
            && !path.is_empty()
        {
            found.push(Candidate::Path(clip(path.to_string(), MAX_ICON)));
        }
    }
    if no_app_icon && let Some(raw) = hints.get("icon_data").and_then(|v| raw_image(v)) {
        found.push(Candidate::Data(raw));
    }
    found
}

/// Reads `(iiibiiay)`. A value of any other shape, or one with too many bytes, is `None`.
fn raw_image(value: &Variant<'_>) -> Option<RawImage> {
    let Variant::Structure(structure) = value else {
        return None;
    };
    let [
        Variant::I32(width),
        Variant::I32(height),
        Variant::I32(rowstride),
        Variant::Bool(has_alpha),
        Variant::I32(bits_per_sample),
        Variant::I32(channels),
        Variant::Array(array),
    ] = structure.fields()
    else {
        return None;
    };
    if array.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let data = array
        .inner()
        .iter()
        .map(|byte| match byte {
            Variant::U8(byte) => Some(*byte),
            _ => None,
        })
        .collect::<Option<Vec<u8>>>()?;
    Some(RawImage {
        width: *width,
        height: *height,
        rowstride: *rowstride,
        has_alpha: *has_alpha,
        bits_per_sample: *bits_per_sample,
        channels: *channels,
        data,
    })
}

/// The payload's image for a file the cache or the theme gave.
pub fn path_image(
    path: &std::path::Path,
    size: Option<(i32, i32)>,
    alpha: Option<bool>,
) -> NotificationImage {
    NotificationImage {
        kind: "path".to_owned(),
        value: path.to_string_lossy().into_owned(),
        width: size.map(|(w, _)| i64::from(w)),
        height: size.map(|(_, h)| i64::from(h)),
        rowstride: None,
        has_alpha: alpha,
    }
}

/// The payload's image for a theme icon name that didn't resolve to a file. `None` for anything
/// that is a path or a URI, which is not a name.
pub fn named_icon_image(text: &str) -> Option<NotificationImage> {
    let name = text.trim();
    if name.is_empty() || name.contains('/') || name.contains(':') {
        return None;
    }
    Some(NotificationImage {
        kind: "named_icon".to_owned(),
        value: name.to_owned(),
        width: None,
        height: None,
        rowstride: None,
        has_alpha: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(value: Variant<'_>) -> OwnedVariant {
        OwnedVariant::try_from(value).expect("owned value")
    }

    fn image_hint(width: i32, bytes: usize) -> OwnedVariant {
        let data: Vec<u8> = (0..bytes).map(|i| i as u8).collect();
        owned(Variant::from((
            width,
            1i32,
            width * 4,
            true,
            8i32,
            4i32,
            data,
        )))
    }

    fn call(app_icon: &str, hints: HashMap<String, OwnedVariant>) -> Parsed {
        parse_notify(
            "app".into(),
            0,
            app_icon.into(),
            "sum".into(),
            "body".into(),
            &[],
            &hints,
            -1,
        )
    }

    #[test]
    fn text_is_clipped_at_a_character_boundary() {
        assert_eq!(clip("héllo".into(), 2), "h");
        assert_eq!(clip("héllo".into(), 3), "hé");
        assert_eq!(clip("abc".into(), 10), "abc");
        let parsed = parse_notify(
            "a".repeat(MAX_APP_NAME + 5),
            7,
            String::new(),
            "é".repeat(MAX_SUMMARY),
            "b".repeat(MAX_BODY * 2),
            &[],
            &HashMap::new(),
            3000,
        );
        assert_eq!(parsed.incoming.app_name.len(), MAX_APP_NAME);
        assert!(parsed.incoming.summary.len() <= MAX_SUMMARY);
        assert_eq!(parsed.incoming.body.len(), MAX_BODY);
        assert_eq!(parsed.incoming.replaces_id, 7);
        assert_eq!(parsed.incoming.expire_timeout_ms, 3000);
    }

    #[test]
    fn actions_are_paired_capped_and_need_a_key() {
        let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            cap_actions(&strings(&["a", "A", "", "nokey", "b", "B", "dangling"])),
            strings(&["a", "A", "b", "B"])
        );
        let many: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        assert_eq!(cap_actions(&many).len(), MAX_ACTIONS * 2);
        let long = vec!["k".repeat(1000), "l".repeat(1000)];
        let capped = cap_actions(&long);
        assert_eq!(capped[0].len(), MAX_ACTION_KEY);
        assert_eq!(capped[1].len(), MAX_ACTION_LABEL);
    }

    #[test]
    fn picture_hints_follow_the_specification_order() {
        let mut hints = HashMap::new();
        hints.insert("image_path".to_owned(), owned(Variant::from("/old.png")));
        hints.insert("image-path".to_owned(), owned(Variant::from("/new.png")));
        hints.insert("image_data".to_owned(), image_hint(1, 4));
        hints.insert("image-data".to_owned(), image_hint(2, 8));
        hints.insert("icon_data".to_owned(), image_hint(3, 12));
        let found = call("", hints.clone()).candidates;
        let kinds: Vec<_> = found
            .iter()
            .map(|c| match c {
                Candidate::Data(raw) => format!("data{}", raw.width),
                Candidate::Path(path) => path.clone(),
            })
            .collect();
        assert_eq!(
            kinds,
            ["data2", "data1", "/new.png", "/old.png", "data3"],
            "icon_data comes last"
        );
        // With an application icon, icon_data is not used.
        let with_icon = call("firefox", hints).candidates;
        assert_eq!(with_icon.len(), 4);
    }

    #[test]
    fn hostile_picture_hints_are_dropped() {
        let mut hints = HashMap::new();
        hints.insert("image-data".to_owned(), image_hint(1, MAX_IMAGE_BYTES + 1));
        hints.insert(
            "image_data".to_owned(),
            owned(Variant::from("not a struct")),
        );
        hints.insert("image-path".to_owned(), owned(Variant::from("")));
        hints.insert("image_path".to_owned(), owned(Variant::U32(5)));
        assert!(call("", hints).candidates.is_empty());
    }

    #[test]
    fn only_urgency_two_is_critical() {
        let urgency = |level: u8| {
            let mut hints = HashMap::new();
            hints.insert("urgency".to_owned(), owned(Variant::U8(level)));
            call("", hints).critical
        };
        assert!(!urgency(0));
        assert!(!urgency(1));
        assert!(urgency(2));
        assert!(!call("", HashMap::new()).critical);
    }

    #[test]
    fn an_unresolved_name_stays_a_name_but_a_path_does_not() {
        assert_eq!(
            named_icon_image(" folder-new ").map(|i| (i.kind, i.value)),
            Some(("named_icon".to_owned(), "folder-new".to_owned()))
        );
        for text in ["", "  ", "/gone.png", "file:///gone.png", "a/b"] {
            assert_eq!(named_icon_image(text), None, "{text:?}");
        }
    }

    #[test]
    fn capabilities_are_what_the_payload_carries() {
        assert_eq!(CAPABILITIES, ["actions", "body", "icon-static"]);
    }
}
