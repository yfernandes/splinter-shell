//! Pure state reducer for desktop notifications.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use splinter_ipc::schema::notifications::{
    NotificationAction, NotificationClosed, NotificationCommandReply, NotificationDnd,
    NotificationImage, NotificationPosted,
};

/// Default expiration timeout in milliseconds when a notification specifies a negative timeout.
pub const DEFAULT_EXPIRE_TIMEOUT_MS: u64 = 5000;

/// Most notifications kept at once, as in zig-shell. A new one past this closes the oldest.
pub const MAX_NOTIFICATIONS: usize = 64;

/// The do-not-disturb flag. Clones share it, so the service can be given one when it is declared
/// and keep the value when a lost bus makes the runtime start the run again.
#[derive(Debug, Clone, Default)]
pub struct DndFlag(Arc<AtomicBool>);

impl DndFlag {
    /// The current value as the `notifications.dnd` payload.
    pub fn snapshot(&self) -> NotificationDnd {
        NotificationDnd {
            enabled: self.0.load(Ordering::Relaxed),
        }
    }

    /// Sets the flag. Returns the new snapshot only when the value changed, which is when to
    /// publish.
    pub fn set(&self, enabled: bool) -> Option<NotificationDnd> {
        (self.0.swap(enabled, Ordering::Relaxed) != enabled).then_some(NotificationDnd { enabled })
    }
}

/// Result of [`NotificationStore::notify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notified {
    /// The posted or replaced notification.
    pub posted: NotificationPosted,
    /// The oldest notification, closed to make room when the store was full.
    pub evicted: Option<NotificationClosed>,
}

/// Reason a desktop notification was closed, matching the freedesktop specification codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum CloseReason {
    /// The notification expired after its timeout elapsed.
    Expired = 1,
    /// The user dismissed the notification.
    Dismissed = 2,
    /// The notification was closed by a `CloseNotification` call.
    Closed = 3,
    /// Undefined or unspecified close reason.
    Undefined = 4,
}

impl CloseReason {
    /// Returns the freedesktop numeric reason code.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// Returns the schema reason string for `notifications.closed`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Expired => "expired",
            Self::Dismissed => "dismissed",
            Self::Closed => "closed",
            Self::Undefined => "undefined",
        }
    }
}

/// Decoded input for creating or replacing a desktop notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingNotification {
    /// Name of the sending application.
    pub app_name: String,
    /// Existing notification ID to replace, or `0` to allocate a new ID.
    pub replaces_id: u32,
    /// Icon name or path for the sending application.
    pub app_icon: String,
    /// Short notification summary.
    pub summary: String,
    /// Notification body text.
    pub body: String,
    /// Flat list of alternating action keys and labels.
    pub actions: Vec<String>,
    /// Optional attached image already in payload form.
    pub image: Option<NotificationImage>,
    /// Requested expiration timeout in milliseconds (`< 0` for default, `0` for never).
    pub expire_timeout_ms: i64,
}

/// Error returned when invoking a notification action fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvokeError {
    /// The target notification ID is not in the store.
    UnknownNotification,
    /// The notification does not define the requested action key.
    UnknownAction,
}

impl InvokeError {
    /// Converts this error into a `notifications.invoke` command reply.
    pub fn to_reply(self) -> NotificationCommandReply {
        NotificationCommandReply {
            ok: false,
            error: Some(self.to_string()),
        }
    }
}

impl fmt::Display for InvokeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNotification => f.write_str("unknown notification"),
            Self::UnknownAction => f.write_str("unknown notification action"),
        }
    }
}

impl std::error::Error for InvokeError {}

/// Parses a flat list of alternating action keys and labels, dropping a trailing key without a label.
pub fn parse_actions<I, S>(raw: I) -> Vec<NotificationAction>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut actions = Vec::new();
    let mut iter = raw.into_iter();
    while let Some(key) = iter.next() {
        if let Some(label) = iter.next() {
            actions.push(NotificationAction {
                key: key.into(),
                label: label.into(),
            });
        }
    }
    actions
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredNotification {
    posted: NotificationPosted,
    deadline: Option<u64>,
}

/// Pure in-memory store for active desktop notifications and their expiration deadlines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationStore {
    entries: Vec<StoredNotification>,
    next_id: u32,
}

impl Default for NotificationStore {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationStore {
    /// Creates an empty notification store with IDs starting at `1`.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
        }
    }

    /// Returns the number of active notifications in the store.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if there are no active notifications in the store.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the active notification with `id`, if present.
    pub fn get(&self, id: u32) -> Option<&NotificationPosted> {
        self.entries
            .iter()
            .find(|entry| entry.posted.id == id)
            .map(|entry| &entry.posted)
    }

    /// Inserts a new notification or replaces an existing one in place.
    ///
    /// When [`MAX_NOTIFICATIONS`] are already stored, a new one closes the oldest with
    /// [`CloseReason::Undefined`].
    pub fn notify(&mut self, input: IncomingNotification, now: u64) -> Notified {
        let actions = parse_actions(input.actions);
        let deadline = resolve_deadline(now, input.expire_timeout_ms);

        if input.replaces_id != 0
            && let Some(existing) = self
                .entries
                .iter_mut()
                .find(|entry| entry.posted.id == input.replaces_id)
        {
            existing.posted = NotificationPosted {
                id: input.replaces_id,
                app_name: input.app_name,
                app_icon: input.app_icon,
                summary: input.summary,
                body: input.body,
                actions,
                image: input.image,
                expire_timeout_ms: input.expire_timeout_ms,
            };
            existing.deadline = deadline;
            return Notified {
                posted: existing.posted.clone(),
                evicted: None,
            };
        }

        let evicted = if self.entries.len() >= MAX_NOTIFICATIONS {
            let oldest = self.entries.remove(0);
            Some(NotificationClosed {
                id: oldest.posted.id,
                reason: CloseReason::Undefined.as_str().to_owned(),
            })
        } else {
            None
        };

        let id = self.allocate_id();
        let posted = NotificationPosted {
            id,
            app_name: input.app_name,
            app_icon: input.app_icon,
            summary: input.summary,
            body: input.body,
            actions,
            image: input.image,
            expire_timeout_ms: input.expire_timeout_ms,
        };
        self.entries.push(StoredNotification {
            posted: posted.clone(),
            deadline,
        });
        Notified { posted, evicted }
    }

    /// Closes and removes the notification with `id`, returning its closed payload if it existed.
    pub fn close(&mut self, id: u32, reason: CloseReason) -> Option<NotificationClosed> {
        let pos = self
            .entries
            .iter()
            .position(|entry| entry.posted.id == id)?;
        self.entries.remove(pos);
        Some(NotificationClosed {
            id,
            reason: reason.as_str().to_owned(),
        })
    }

    /// Closes and removes every notification with `reason`, in id order.
    pub fn clear(&mut self, reason: CloseReason) -> Vec<NotificationClosed> {
        let mut ids: Vec<u32> = self
            .entries
            .drain(..)
            .map(|entry| entry.posted.id)
            .collect();
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| NotificationClosed {
                id,
                reason: reason.as_str().to_owned(),
            })
            .collect()
    }

    /// Validates that `id` exists and defines `action`, leaving the notification open.
    pub fn invoke(&self, id: u32, action: &str) -> Result<(), InvokeError> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.posted.id == id)
            .ok_or(InvokeError::UnknownNotification)?;

        if entry.posted.actions.iter().any(|a| a.key == action) {
            Ok(())
        } else {
            Err(InvokeError::UnknownAction)
        }
    }

    /// Expires all notifications whose deadline is at or before `now`, ordered by deadline.
    pub fn expire(&mut self, now: u64) -> Vec<NotificationClosed> {
        let mut expired: Vec<(u64, usize, u32)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| {
                entry
                    .deadline
                    .filter(|&deadline| deadline <= now)
                    .map(|deadline| (deadline, idx, entry.posted.id))
            })
            .collect();

        if expired.is_empty() {
            return Vec::new();
        }

        expired.sort_by_key(|&(deadline, idx, _)| (deadline, idx));
        self.entries
            .retain(|entry| entry.deadline.is_none_or(|deadline| deadline > now));

        expired
            .into_iter()
            .map(|(_, _, id)| NotificationClosed {
                id,
                reason: CloseReason::Expired.as_str().to_owned(),
            })
            .collect()
    }

    /// Returns the earliest expiration deadline in milliseconds among active notifications, if any.
    pub fn next_deadline(&self) -> Option<u64> {
        self.entries.iter().filter_map(|entry| entry.deadline).min()
    }

    fn allocate_id(&mut self) -> u32 {
        let mut candidate = if self.next_id == 0 { 1 } else { self.next_id };
        let max_attempts = self.entries.len().saturating_add(1);
        for _ in 0..max_attempts {
            if !self
                .entries
                .iter()
                .any(|entry| entry.posted.id == candidate)
            {
                self.next_id = next_nonzero_id(candidate);
                return candidate;
            }
            candidate = next_nonzero_id(candidate);
        }
        candidate
    }
}

fn next_nonzero_id(id: u32) -> u32 {
    if id == u32::MAX { 1 } else { id + 1 }
}

fn resolve_deadline(now: u64, expire_timeout_ms: i64) -> Option<u64> {
    if expire_timeout_ms == 0 {
        None
    } else if expire_timeout_ms < 0 {
        Some(now.saturating_add(DEFAULT_EXPIRE_TIMEOUT_MS))
    } else {
        Some(now.saturating_add(expire_timeout_ms.unsigned_abs()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input(summary: &str) -> IncomingNotification {
        IncomingNotification {
            app_name: "notify-send".to_owned(),
            replaces_id: 0,
            app_icon: "dialog-information".to_owned(),
            summary: summary.to_owned(),
            body: "body".to_owned(),
            actions: vec!["reply".to_owned(), "Reply".to_owned()],
            image: None,
            expire_timeout_ms: 1000,
        }
    }

    #[test]
    fn new_notification_assigns_ids_and_preserves_fields() {
        let mut store = NotificationStore::new();
        assert!(store.is_empty());
        assert_eq!(store.next_deadline(), None);

        let image = NotificationImage {
            kind: "path".to_owned(),
            value: "/tmp/icon.png".to_owned(),
            width: Some(32),
            height: Some(32),
            rowstride: None,
            has_alpha: Some(true),
        };
        let mut first_input = sample_input("First");
        first_input.image = Some(image.clone());
        let first = store.notify(first_input, 100).posted;
        let second = store.notify(sample_input("Second"), 150).posted;

        assert_eq!(first.id, 1);
        assert_eq!(first.app_name, "notify-send");
        assert_eq!(first.app_icon, "dialog-information");
        assert_eq!(first.summary, "First");
        assert_eq!(first.body, "body");
        assert_eq!(
            first.actions,
            vec![NotificationAction {
                key: "reply".to_owned(),
                label: "Reply".to_owned(),
            }]
        );
        assert_eq!(first.image, Some(image));
        assert_eq!(first.expire_timeout_ms, 1000);

        assert_eq!(second.id, 2);
        assert_eq!(store.len(), 2);
        assert_eq!(store.get(1), Some(&first));
        assert_eq!(store.get(2), Some(&second));
    }

    #[test]
    fn replaces_id_known_updates_in_place_and_restarts_timeout() {
        let mut store = NotificationStore::new();
        let initial = store.notify(sample_input("Initial"), 100).posted;
        assert_eq!(initial.id, 1);
        assert_eq!(store.next_deadline(), Some(1100));

        let mut replacement = sample_input("Updated");
        replacement.replaces_id = 1;
        replacement.body = "new body".to_owned();
        replacement.expire_timeout_ms = 2000;

        let updated = store.notify(replacement, 600).posted;
        assert_eq!(updated.id, 1);
        assert_eq!(updated.summary, "Updated");
        assert_eq!(updated.body, "new body");
        assert_eq!(store.len(), 1);
        assert_eq!(store.next_deadline(), Some(2600));

        assert!(store.expire(1500).is_empty());
        assert_eq!(store.len(), 1);

        let closed = store.expire(2600);
        assert_eq!(
            closed,
            vec![NotificationClosed {
                id: 1,
                reason: "expired".to_owned(),
            }]
        );
        assert!(store.is_empty());
    }

    #[test]
    fn replaces_id_unknown_or_zero_allocates_new_id() {
        let mut store = NotificationStore::new();

        let mut zero = sample_input("Zero");
        zero.replaces_id = 0;
        let first = store.notify(zero, 0).posted;
        assert_eq!(first.id, 1);

        let mut unknown = sample_input("Unknown");
        unknown.replaces_id = 999;
        let second = store.notify(unknown, 0).posted;
        assert_eq!(second.id, 2);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn expire_several_at_once_in_deadline_order() {
        let mut store = NotificationStore::new();

        let mut n1 = sample_input("Later");
        n1.expire_timeout_ms = 300;
        store.notify(n1, 0);

        let mut n2 = sample_input("Earliest");
        n2.expire_timeout_ms = 100;
        store.notify(n2, 0);

        let mut n3 = sample_input("Middle A");
        n3.expire_timeout_ms = 200;
        store.notify(n3, 0);

        let mut n4 = sample_input("Middle B");
        n4.expire_timeout_ms = 150;
        store.notify(n4, 50);

        assert_eq!(store.next_deadline(), Some(100));
        let closed = store.expire(200);
        assert_eq!(
            closed,
            vec![
                NotificationClosed {
                    id: 2,
                    reason: "expired".to_owned(),
                },
                NotificationClosed {
                    id: 3,
                    reason: "expired".to_owned(),
                },
                NotificationClosed {
                    id: 4,
                    reason: "expired".to_owned(),
                },
            ]
        );
        assert_eq!(store.len(), 1);
        assert_eq!(store.next_deadline(), Some(300));
    }

    #[test]
    fn timeout_zero_never_expires_and_negative_uses_default_without_overflow() {
        let mut store = NotificationStore::new();

        let mut persistent = sample_input("Persistent");
        persistent.expire_timeout_ms = 0;
        store.notify(persistent, 100);
        assert_eq!(store.next_deadline(), None);
        assert!(store.expire(u64::MAX).is_empty());
        assert_eq!(store.len(), 1);

        let mut default_timeout = sample_input("Default");
        default_timeout.expire_timeout_ms = -1;
        store.notify(default_timeout, 1000);
        assert_eq!(store.next_deadline(), Some(6000));
        assert!(store.expire(5999).is_empty());
        assert_eq!(
            store.expire(6000),
            vec![NotificationClosed {
                id: 2,
                reason: "expired".to_owned(),
            }]
        );

        let mut saturating = sample_input("Saturating");
        saturating.expire_timeout_ms = -5;
        store.notify(saturating, u64::MAX - 100);
        assert_eq!(store.next_deadline(), Some(u64::MAX));
    }

    #[test]
    fn user_close_and_close_reasons() {
        assert_eq!(CloseReason::Expired.code(), 1);
        assert_eq!(CloseReason::Expired.as_str(), "expired");
        assert_eq!(CloseReason::Dismissed.code(), 2);
        assert_eq!(CloseReason::Dismissed.as_str(), "dismissed");
        assert_eq!(CloseReason::Closed.code(), 3);
        assert_eq!(CloseReason::Closed.as_str(), "closed");
        assert_eq!(CloseReason::Undefined.code(), 4);
        assert_eq!(CloseReason::Undefined.as_str(), "undefined");

        let mut store = NotificationStore::new();
        let posted = store.notify(sample_input("Dismiss me"), 100).posted;
        assert_eq!(store.next_deadline(), Some(1100));

        let closed = store.close(posted.id, CloseReason::Dismissed);
        assert_eq!(
            closed,
            Some(NotificationClosed {
                id: 1,
                reason: "dismissed".to_owned(),
            })
        );
        assert!(store.is_empty());
        assert_eq!(store.next_deadline(), None);
        assert_eq!(store.close(posted.id, CloseReason::Closed), None);
    }

    #[test]
    fn action_invoke_and_unknown_errors() {
        let mut store = NotificationStore::new();
        let posted = store.notify(sample_input("Actionable"), 100).posted;

        assert_eq!(store.invoke(posted.id, "reply"), Ok(()));
        assert_eq!(store.len(), 1);

        assert_eq!(
            store.invoke(posted.id, "missing"),
            Err(InvokeError::UnknownAction)
        );
        assert_eq!(store.len(), 1);

        assert_eq!(
            store.invoke(999, "reply"),
            Err(InvokeError::UnknownNotification)
        );
        assert_eq!(
            InvokeError::UnknownAction.to_reply(),
            NotificationCommandReply {
                ok: false,
                error: Some("unknown notification action".to_owned()),
            }
        );
    }

    #[test]
    fn odd_action_list_drops_trailing_key() {
        let actions = parse_actions(["open", "Open", "reply", "Reply", "dangling"]);
        assert_eq!(
            actions,
            vec![
                NotificationAction {
                    key: "open".to_owned(),
                    label: "Open".to_owned(),
                },
                NotificationAction {
                    key: "reply".to_owned(),
                    label: "Reply".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn id_wrap_skips_zero_and_active_ids() {
        let mut store = NotificationStore::new();
        let first = store.notify(sample_input("Still active"), 0).posted;
        assert_eq!(first.id, 1);

        store.next_id = u32::MAX;
        let wrapped_max = store.notify(sample_input("At max"), 0).posted;
        assert_eq!(wrapped_max.id, u32::MAX);

        let wrapped_next = store.notify(sample_input("After wrap"), 0).posted;
        assert_eq!(wrapped_next.id, 2);
        assert_eq!(store.len(), 3);
    }

    #[test]
    fn store_full_closes_the_oldest() {
        let mut store = NotificationStore::new();
        let first = store.notify(sample_input("First"), 0).posted;
        for _ in 1..MAX_NOTIFICATIONS {
            assert_eq!(store.notify(sample_input("Filler"), 0).evicted, None);
        }
        let notified = store.notify(sample_input("One too many"), 0);
        assert_eq!(notified.evicted.map(|closed| closed.id), Some(first.id));
        assert_eq!(store.len(), MAX_NOTIFICATIONS);
        assert!(store.get(first.id).is_none());
    }

    #[test]
    fn dnd_reports_only_a_change() {
        let flag = DndFlag::default();
        assert!(!flag.snapshot().enabled);
        assert_eq!(flag.set(false), None);
        assert_eq!(flag.set(true), Some(NotificationDnd { enabled: true }));
        assert_eq!(flag.set(true), None);
        // A clone is the same flag: this is how a restarted run keeps it.
        let again = flag.clone();
        assert!(again.snapshot().enabled);
        assert_eq!(again.set(false), Some(NotificationDnd { enabled: false }));
        assert!(!flag.snapshot().enabled);
    }

    #[test]
    fn clear_closes_everything_in_id_order_as_dismissed() {
        let mut store = NotificationStore::new();
        assert!(store.clear(CloseReason::Dismissed).is_empty());
        for summary in ["a", "b", "c"] {
            store.notify(sample_input(summary), 0);
        }
        // Replacing keeps the id; closing one leaves a gap.
        let mut replace = sample_input("b2");
        replace.replaces_id = 2;
        store.notify(replace, 0);
        store.close(1, CloseReason::Closed);
        store.notify(sample_input("d"), 0);

        let closed = store.clear(CloseReason::Dismissed);
        let ids: Vec<u32> = closed.iter().map(|c| c.id).collect();
        assert_eq!(ids, [2, 3, 4]);
        assert!(closed.iter().all(|c| c.reason == "dismissed"));
        assert!(store.is_empty());
        assert_eq!(store.next_deadline(), None);
        assert!(store.clear(CloseReason::Dismissed).is_empty());
        // Ids keep counting: a new notification never reuses a cleared one at once.
        assert_eq!(store.notify(sample_input("e"), 0).posted.id, 5);
    }
}
