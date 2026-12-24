//! The queue of lines waiting for one socket client, filled by the main thread and emptied by the
//! connection's task.
//!
//! Two bounds, counted apart. Lines that must arrive may be [`LINES`] deep: one more is refused,
//! and the caller drops the client. A plugin's transient events may be
//! [`TRANSIENT_QUEUE`] deep: one more pushes out the oldest, and a `bus.dropped` line with the
//! count stands where the gap starts. Neither side ever waits for the other beyond the lock.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use splinter_ipc::broker::{TRANSIENT_QUEUE, dropped_notice};
use tokio::sync::Notify;

/// Lines that must arrive and may wait for one client to read them.
pub const LINES: usize = 256;

enum Item {
    Line(String),
    Transient(String),
    Dropped(u64),
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Item>,
    lines: usize,
    transient: usize,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Notify,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        // Nothing panics halfway through a change.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Why a line was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The client doesn't read fast enough.
    Full,
    /// The connection is gone.
    Closed,
}

/// The main thread's end.
pub struct Outbox(Arc<Shared>);

/// The connection task's end.
pub struct Outgoing(Arc<Shared>);

pub fn outbox() -> (Outbox, Outgoing) {
    let shared = Arc::<Shared>::default();
    (Outbox(shared.clone()), Outgoing(shared))
}

impl Outbox {
    /// Queues a line that must arrive.
    pub fn send(&self, line: String) -> Result<(), Refused> {
        self.push(|queue| {
            if queue.lines >= LINES {
                return Err(Refused::Full);
            }
            queue.lines += 1;
            queue.items.push_back(Item::Line(line));
            Ok(())
        })
    }

    /// Queues a transient event, dropping the oldest one if there are too many.
    pub fn send_transient(&self, line: String) -> Result<(), Refused> {
        self.push(|queue| {
            if queue.transient >= TRANSIENT_QUEUE {
                queue.drop_oldest();
            }
            queue.transient += 1;
            queue.items.push_back(Item::Transient(line));
            Ok(())
        })
    }

    /// Tells the client that `count` events were dropped before they got here.
    pub fn send_dropped(&self, count: u64) -> Result<(), Refused> {
        self.push(|queue| {
            match queue.notice() {
                Some((_, dropped)) => *dropped += count,
                None => queue.items.push_back(Item::Dropped(count)),
            }
            Ok(())
        })
    }

    fn push(&self, add: impl FnOnce(&mut Queue) -> Result<(), Refused>) -> Result<(), Refused> {
        let mut queue = self.0.lock();
        if queue.closed {
            return Err(Refused::Closed);
        }
        add(&mut queue)?;
        drop(queue);
        self.0.ready.notify_one();
        Ok(())
    }
}

impl Queue {
    /// The waiting notice, if any. There is at most one: later drops are added to it.
    fn notice(&mut self) -> Option<(usize, &mut u64)> {
        self.items
            .iter_mut()
            .enumerate()
            .find_map(|(at, item)| match item {
                Item::Dropped(count) => Some((at, count)),
                _ => None,
            })
    }

    fn drop_oldest(&mut self) {
        let oldest = self
            .items
            .iter()
            .position(|item| matches!(item, Item::Transient(_)));
        let Some(at) = oldest else {
            return;
        };
        self.transient -= 1;
        if let Some((_, count)) = self.notice() {
            *count += 1;
            self.items.remove(at);
        } else {
            self.items[at] = Item::Dropped(1);
        }
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.ready.notify_one();
    }
}

impl Outgoing {
    /// The next line, or `None` once the main thread let go and the queue is empty. Nothing is
    /// lost if the future is dropped before it finishes.
    pub async fn recv(&mut self) -> Option<String> {
        loop {
            {
                let mut queue = self.0.lock();
                match queue.items.pop_front() {
                    Some(Item::Line(line)) => {
                        queue.lines -= 1;
                        return Some(line);
                    }
                    Some(Item::Transient(line)) => {
                        queue.transient -= 1;
                        return Some(line);
                    }
                    Some(Item::Dropped(count)) => {
                        let mut line = dropped_notice(count).encode_string().unwrap_or_default();
                        line.push('\n');
                        return Some(line);
                    }
                    None if queue.closed => return None,
                    None => {}
                }
            }
            self.0.ready.notified().await;
        }
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        let mut queue = self.0.lock();
        queue.closed = true;
        queue.items.clear();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn drain(outbox: Outbox, mut outgoing: Outgoing) -> Vec<String> {
        drop(outbox);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut lines = Vec::new();
            while let Some(line) = outgoing.recv().await {
                lines.push(line);
            }
            lines
        })
    }

    fn count(line: &str) -> Value {
        let notice: Value = serde_json::from_str(line).unwrap();
        assert_eq!(notice["channel"], json!("bus.dropped"));
        notice["payload"]["count"].clone()
    }

    #[test]
    fn overflowing_events_drop_the_oldest_and_leave_one_notice_in_their_place() {
        let (outbox, outgoing) = outbox();
        outbox.send("first".into()).unwrap();
        for n in 0..TRANSIENT_QUEUE + 3 {
            outbox.send_transient(n.to_string()).unwrap();
        }
        outbox.send("last".into()).unwrap();
        let lines = drain(outbox, outgoing);
        assert_eq!(lines.len(), TRANSIENT_QUEUE + 3);
        assert_eq!(lines[0], "first");
        assert_eq!(count(&lines[1]), json!(3));
        assert_eq!(lines[2], "3", "the oldest that is left");
        assert_eq!(lines.last().unwrap(), "last");
    }

    #[test]
    fn drops_made_before_the_queue_are_added_to_the_notice() {
        let (outbox, outgoing) = outbox();
        outbox.send_dropped(5).unwrap();
        for n in 0..=TRANSIENT_QUEUE {
            outbox.send_transient(n.to_string()).unwrap();
        }
        outbox.send_dropped(2).unwrap();
        let lines = drain(outbox, outgoing);
        assert_eq!(count(&lines[0]), json!(8));
        assert_eq!(lines.len(), 1 + TRANSIENT_QUEUE);
    }

    #[test]
    fn events_never_use_up_the_room_of_lines_that_must_arrive() {
        let (outbox, _outgoing) = outbox();
        for _ in 0..2 * TRANSIENT_QUEUE {
            outbox.send_transient(String::new()).unwrap();
        }
        for _ in 0..LINES {
            outbox.send(String::new()).unwrap();
        }
        assert_eq!(outbox.send(String::new()), Err(Refused::Full));
        assert_eq!(outbox.send_transient(String::new()), Ok(()));
    }

    #[test]
    fn a_connection_that_ended_refuses_lines() {
        let (outbox, outgoing) = outbox();
        drop(outgoing);
        assert_eq!(outbox.send(String::new()), Err(Refused::Closed));
    }

    #[test]
    fn a_waiting_receiver_wakes_for_a_line_and_for_the_end() {
        let (outbox, mut outgoing) = outbox();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let send = async {
                tokio::task::yield_now().await;
                outbox.send("a".into()).unwrap();
                tokio::task::yield_now().await;
                drop(outbox);
            };
            let receive = async {
                assert_eq!(outgoing.recv().await.as_deref(), Some("a"));
                assert_eq!(outgoing.recv().await, None);
            };
            tokio::join!(receive, send);
        });
    }
}
