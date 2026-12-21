//! The client side of `zwp_text_input_v3`, without the Wayland objects.
//!
//! `Session` turns the focused field into protocol requests and the compositor's events into
//! `Edit`s. The Wayland code owns the proxy and sends the requests; `JsPage::apply_ime` runs the edits.

use blitz_dom::NodeId;

/// The most surrounding text the protocol allows, in bytes.
const MAX_SURROUNDING: usize = 4000;

/// Everything between two `done` events. It is applied in this order: remove the old preedit,
/// delete around the caret, insert the commit, then show the new preedit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub delete_before: usize,
    pub delete_after: usize,
    pub commit: String,
    pub preedit: String,
    /// The caret or highlight inside `preedit`, in bytes. `None` hides the caret.
    pub cursor: Option<(usize, usize)>,
}

impl Default for Edit {
    fn default() -> Self {
        Self {
            delete_before: 0,
            delete_after: 0,
            commit: String::new(),
            preedit: String::new(),
            cursor: Some((0, 0)),
        }
    }
}

impl Edit {
    /// Take a `preedit_string` event. The offsets come from another process, and parley panics
    /// on ones past the end, so move them back to a character boundary inside the text.
    pub fn set_preedit(&mut self, text: Option<String>, begin: i32, end: i32) {
        let text = text.unwrap_or_default();
        let offset = |at: i32| Some(text.floor_char_boundary(usize::try_from(at).ok()?));
        self.cursor = offset(begin).zip(offset(end));
        self.preedit = text;
    }

    /// Whether this changes nothing in a field that has no preedit.
    pub fn is_empty(&self) -> bool {
        self.delete_before == 0
            && self.delete_after == 0
            && self.commit.is_empty()
            && self.preedit.is_empty()
    }
}

/// The focused text field, as the input method needs to know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub id: NodeId,
    /// The text without the preedit, and the selection's byte offsets in it.
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
    /// Whether the field is showing a preedit.
    pub composing: bool,
    pub password: bool,
    /// Where the text being edited is: `(x, y, width, height)` on the surface.
    pub area: (i32, i32, i32, i32),
}

/// Text around the caret, with the caret's and the anchor's byte offsets in it.
type Surrounding = (String, i32, i32);

impl Field {
    /// `None` when there is nothing to tell: a password, or a selection over the size limit.
    fn surrounding(&self) -> Option<Surrounding> {
        let (low, high) = (self.cursor.min(self.anchor), self.cursor.max(self.anchor));
        let spare = MAX_SURROUNDING.checked_sub(high - low)?;
        if self.password {
            return None;
        }
        let start = self.text.ceil_char_boundary(low.saturating_sub(spare / 2));
        let end = self.text.floor_char_boundary(start + MAX_SURROUNDING);
        let offset = |at: usize| (at - start) as i32;
        Some((
            self.text[start..end].to_owned(),
            offset(self.cursor),
            offset(self.anchor),
        ))
    }
}

/// A `zwp_text_input_v3` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Enable,
    Disable,
    SurroundingText(Surrounding),
    /// The text changed for a reason other than the input method.
    ChangedByOther,
    /// Mark the field as a password: hidden and not to be stored.
    Password,
    CursorRectangle(i32, i32, i32, i32),
    Commit,
}

/// What the compositor was last told about the enabled field.
struct Sent {
    id: NodeId,
    surrounding: Option<Surrounding>,
    area: (i32, i32, i32, i32),
}

#[derive(Default)]
pub struct Session {
    /// Whether one of our surfaces has text-input focus. Requests are ignored otherwise.
    entered: bool,
    /// Whether nothing has been enabled since the last enter.
    just_entered: bool,
    sent: Option<Sent>,
    /// Commits so far. `done` echoes the count the compositor had seen.
    commits: u32,
    /// The events since the last `done`.
    pub pending: Edit,
    /// Whether the last `done` was for an older state than the one we sent. The protocol asks
    /// to hold updates until it catches up.
    outdated: bool,
    /// Whether the input method made the latest change.
    by_ime: bool,
    /// Whether the input method believes it has a preedit in the field.
    composing: bool,
}

impl Session {
    pub fn enter(&mut self) {
        self.reset(true);
    }

    pub fn leave(&mut self) {
        self.reset(false);
    }

    /// Entering and leaving both invalidate all state except the commit count.
    fn reset(&mut self, entered: bool) {
        *self = Self {
            entered,
            just_entered: entered,
            commits: self.commits,
            ..Self::default()
        };
    }

    pub fn done(&mut self, serial: u32) -> Edit {
        self.outdated = serial != self.commits;
        self.by_ime = true;
        let edit = std::mem::take(&mut self.pending);
        self.composing = !edit.preedit.is_empty();
        edit
    }

    /// The user typed or clicked, so any change from here on isn't the input method's.
    pub fn user_input(&mut self) {
        self.outdated = false;
        self.by_ime = false;
    }

    /// The requests that bring the compositor up to date with `field`, the focused text field.
    pub fn sync(&mut self, field: Option<&Field>) -> Vec<Request> {
        let mut requests = Vec::new();
        if !self.entered {
            return requests;
        }
        // A click or a script ended the preedit in the field. The only way to make the input
        // method drop it too is to start over.
        let interrupted = self.composing && field.is_some_and(|field| !field.composing);
        let same = self.sent.as_ref().map(|sent| sent.id) == field.map(|field| field.id);
        if self.sent.is_some() && (!same || interrupted) {
            requests.extend([Request::Disable, Request::Commit]);
            self.sent = None;
            self.composing = false;
        }
        if let Some(field) = field {
            let surrounding = field.surrounding();
            let (x, y, width, height) = field.area;
            let area = Request::CursorRectangle(x, y, width, height);
            let before = requests.len();
            match &self.sent {
                None => {
                    // Hyprland 0.57 still counts the field as enabled after a leave, so enabling it
                    // again would not wake the input method. Disabling in the same commit does.
                    if std::mem::take(&mut self.just_entered) {
                        requests.push(Request::Disable);
                    }
                    requests.push(Request::Enable);
                    requests.extend(surrounding.clone().map(Request::SurroundingText));
                    if field.password {
                        requests.push(Request::Password);
                    }
                    requests.push(area);
                }
                Some(_) if self.outdated => return requests,
                Some(sent) => {
                    if sent.surrounding != surrounding {
                        requests.extend(surrounding.clone().map(Request::SurroundingText));
                        if !self.by_ime {
                            requests.push(Request::ChangedByOther);
                        }
                    }
                    if sent.area != field.area {
                        requests.push(area);
                    }
                }
            }
            if requests.len() > before {
                requests.push(Request::Commit);
                self.by_ime = false;
            }
            self.sent = Some(Sent {
                id: field.id,
                surrounding,
                area: field.area,
            });
        }
        let commits = requests.iter().filter(|r| **r == Request::Commit).count();
        self.commits = self.commits.wrapping_add(commits as u32);
        requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str) -> Field {
        Field {
            id: NodeId::from_u64(1),
            text: text.into(),
            cursor: text.len(),
            anchor: text.len(),
            composing: false,
            password: false,
            area: (10, 20, 30, 16),
        }
    }

    fn around(text: &str, cursor: i32, anchor: i32) -> Request {
        Request::SurroundingText((text.into(), cursor, anchor))
    }

    const AREA: Request = Request::CursorRectangle(10, 20, 30, 16);

    /// A session that has enabled `field`, with one commit sent.
    fn enabled(field: &Field) -> Session {
        let mut session = Session::default();
        session.enter();
        session.sync(Some(field));
        session
    }

    #[test]
    fn enabled_only_while_a_field_has_focus_on_an_entered_surface() {
        let mut session = Session::default();
        let field = field("fi");
        assert_eq!(session.sync(Some(&field)), []);
        session.enter();
        assert_eq!(session.sync(None), []);
        // One commit, so `done` serials still match.
        let enable = [
            Request::Disable,
            Request::Enable,
            around("fi", 2, 2),
            AREA,
            Request::Commit,
        ];
        assert_eq!(session.sync(Some(&field)), enable);
        assert_eq!(session.sync(Some(&field)), [], "nothing changed");
        assert_eq!(session.sync(None), [Request::Disable, Request::Commit]);
        assert_eq!(session.sync(None), []);

        // Leaving invalidates the state, so the next enter sends all of it again, including the
        // disable that makes Hyprland wake the input method.
        assert_eq!(session.sync(Some(&field)), enable[1..]);
        session.leave();
        assert_eq!(session.sync(None), []);
        session.enter();
        assert_eq!(session.sync(Some(&field)), enable);
    }

    #[test]
    fn another_field_gets_a_fresh_enable() {
        let first = field("a");
        let mut session = enabled(&first);
        let second = Field {
            id: NodeId::from_u64(2),
            ..first
        };
        let requests = session.sync(Some(&second));
        assert_eq!(
            requests[..3],
            [Request::Disable, Request::Commit, Request::Enable]
        );
    }

    #[test]
    fn changes_say_who_made_them() {
        let mut session = enabled(&field("a"));
        session.user_input();
        assert_eq!(
            session.sync(Some(&field("ab"))),
            [around("ab", 2, 2), Request::ChangedByOther, Request::Commit]
        );
        session.pending.commit = "c".into();
        assert_eq!(session.done(2).commit, "c");
        assert_eq!(
            session.sync(Some(&field("abc"))),
            [around("abc", 3, 3), Request::Commit]
        );
        assert!(session.done(3).is_empty(), "pending events apply once");
    }

    #[test]
    fn updates_wait_for_the_compositor_to_catch_up() {
        let mut session = enabled(&field("a"));
        session.done(0);
        assert_eq!(session.sync(Some(&field("ab"))), []);
        session.done(1);
        assert_eq!(session.sync(Some(&field("ab"))).len(), 2);
        // Losing focus can't wait.
        session.done(1);
        assert_eq!(session.sync(None), [Request::Disable, Request::Commit]);
    }

    #[test]
    fn a_preedit_that_ended_without_the_input_method_restarts_it() {
        let idle = field("a");
        let mut session = enabled(&idle);
        session.pending.set_preedit(Some("b".into()), 1, 1);
        session.done(1);
        let composing = Field {
            composing: true,
            ..idle.clone()
        };
        assert_eq!(session.sync(Some(&composing)), []);
        let requests = session.sync(Some(&idle));
        assert_eq!(
            requests[..3],
            [Request::Disable, Request::Commit, Request::Enable]
        );
        assert_eq!(session.sync(Some(&idle)), []);
    }

    #[test]
    fn preedit_offsets_are_made_safe() {
        let cursor = |begin, end| {
            let mut edit = Edit::default();
            edit.set_preedit(Some("仮名".into()), begin, end);
            edit.cursor
        };
        assert_eq!(cursor(3, 6), Some((3, 6)));
        assert_eq!(cursor(4, 99), Some((3, 6)));
        assert_eq!(cursor(-1, -1), None);
        let mut edit = Edit::default();
        edit.set_preedit(None, 0, 0);
        assert_eq!(edit, Edit::default());
    }

    #[test]
    fn surrounding_text_is_cut_to_the_limit_around_the_selection() {
        let mut field = field(&"仮".repeat(3000));
        (field.cursor, field.anchor) = (4500, 4503);
        let (text, cursor, anchor) = field.surrounding().unwrap();
        assert!(text.len() <= MAX_SURROUNDING && text.len() > MAX_SURROUNDING - 6);
        assert_eq!(anchor - cursor, 3);
        assert!(text.is_char_boundary(cursor as usize));
        (field.cursor, field.anchor) = (0, 9000);
        assert_eq!(field.surrounding(), None);
    }

    #[test]
    fn passwords_are_marked_and_never_sent() {
        let secret = Field {
            password: true,
            ..field("hunter2")
        };
        let mut session = Session::default();
        session.enter();
        let requests = session.sync(Some(&secret));
        let expected = [
            Request::Disable,
            Request::Enable,
            Request::Password,
            AREA,
            Request::Commit,
        ];
        assert_eq!(requests, expected);
    }
}
