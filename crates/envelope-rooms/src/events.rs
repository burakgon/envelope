//! What happens in a mailbox, for the devices that listen: numbered, kept for
//! a while so that a device that was away gets what it missed, and merged when
//! much of the same happens at once.
//!
//! Devices read from one buffer, each at its own place in it, so a slow one
//! costs nothing: it falls out of the buffer and starts over.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use envelope_core::model::EngineEvent;
use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::Instant;

/// Kept for devices that come back: this many events, of this size together.
const KEPT: usize = 512;
const KEPT_BYTES: usize = 128 * 1024;
/// A burst comes as one event per kind this often. The first event of it is
/// sent at once.
const MERGE: Duration = Duration::from_millis(100);
/// Conversations in a merged event; more than that start another one.
const IDS: usize = 500;

pub(crate) struct Hub {
    /// Numbers mean something only within one opening of the mailbox.
    epoch: String,
    state: Mutex<State>,
    /// The newest number, for the readers to wait on; closed with the room.
    newest: watch::Sender<u64>,
    runtime: Handle,
}

#[derive(Default)]
struct State {
    seq: u64,
    kept: VecDeque<Event>,
    bytes: usize,
    /// What happened since the last sending, waiting to be merged with more.
    waiting: Vec<EngineEvent>,
    sent_at: Option<Instant>,
    scheduled: bool,
}

/// An event as it is sent.
struct Event {
    seq: u64,
    text: Bytes,
}

/// What a reader gets next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Events up to this number.
    Events(u64, Bytes),
    /// Nothing new yet.
    Nothing,
    /// What comes next is gone: the reader was too slow.
    Gone,
}

impl Hub {
    pub fn new(runtime: Handle) -> Arc<Hub> {
        let epoch = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
        Arc::new(Hub {
            epoch,
            state: Mutex::new(State::default()),
            newest: watch::channel(0).0,
            runtime,
        })
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    /// Tells when there is something new to read.
    pub fn news(&self) -> watch::Receiver<u64> {
        self.newest.subscribe()
    }

    /// Something happened in the engine. At once when nothing did lately,
    /// else merged with what else happens in the next moments.
    pub fn engine(self: &Arc<Hub>, event: EngineEvent) {
        let wait = {
            let mut state = self.state.lock();
            merge(&mut state.waiting, event);
            if state.scheduled {
                return;
            }
            let since = state.sent_at.map(|at| at.elapsed());
            match since {
                Some(since) if since < MERGE => {
                    state.scheduled = true;
                    MERGE - since
                }
                _ => {
                    self.send_waiting(&mut state);
                    return;
                }
            }
        };
        let hub = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(wait).await;
            let mut state = hub.state.lock();
            state.scheduled = false;
            hub.send_waiting(&mut state);
        });
    }

    /// Something else the devices should know of, by its name.
    pub fn publish(&self, name: &str, data: &serde_json::Value) {
        let mut state = self.state.lock();
        // In order: what happened before is sent before.
        self.send_waiting(&mut state);
        self.push(&mut state, name, &data.to_string());
        self.newest.send_replace(state.seq);
    }

    fn send_waiting(&self, state: &mut State) {
        if state.waiting.is_empty() {
            return;
        }
        state.sent_at = Some(Instant::now());
        for event in std::mem::take(&mut state.waiting) {
            match serde_json::to_string(&event) {
                Ok(data) => self.push(state, "engine", &data),
                Err(e) => tracing::error!("an event could not be written: {e}"),
            }
        }
        self.newest.send_replace(state.seq);
    }

    fn push(&self, state: &mut State, name: &str, data: &str) {
        state.seq += 1;
        let seq = state.seq;
        let text = write(&self.epoch, seq, name, data);
        state.bytes += text.len();
        state.kept.push_back(Event { seq, text });
        while state.kept.len() > KEPT || (state.bytes > KEPT_BYTES && state.kept.len() > 1) {
            let Some(old) = state.kept.pop_front() else {
                break;
            };
            state.bytes -= old.text.len();
        }
    }

    /// The place of a device that listens from now on.
    pub fn now(&self) -> u64 {
        self.state.lock().seq
    }

    /// The place of a device that was here before and heard up to `id`
    /// (`<epoch>.<seq>`); `None` when what it missed is gone.
    pub fn resume(&self, id: &str) -> Option<u64> {
        let (epoch, seq) = id.split_once('.')?;
        if epoch != self.epoch {
            return None;
        }
        let seq: u64 = seq.parse().ok()?;
        let state = self.state.lock();
        (seq <= state.seq && seq >= state.before_kept()).then_some(seq)
    }

    /// What came after number `after`, a piece at a time.
    pub fn read(&self, after: u64) -> Next {
        const PIECE: usize = 64 * 1024;
        let state = self.state.lock();
        if after >= state.seq {
            return Next::Nothing;
        }
        if after < state.before_kept() {
            return Next::Gone;
        }
        // Numbers have no gaps, so the place of the next one is known.
        let first = (after - state.before_kept()) as usize;
        let mut piece = Vec::new();
        let mut last = after;
        for event in state.kept.range(first..) {
            if !piece.is_empty() && piece.len() + event.text.len() > PIECE {
                break;
            }
            // Most of the time there is one, which needs no copy.
            if last == after && event.seq == state.seq {
                return Next::Events(event.seq, event.text.clone());
            }
            piece.extend_from_slice(&event.text);
            last = event.seq;
        }
        Next::Events(last, piece.into())
    }

    /// Nobody listens: what was kept is given back. A device that heard
    /// everything still goes on where it was.
    pub fn rest(&self) {
        let mut state = self.state.lock();
        state.kept = VecDeque::new();
        state.bytes = 0;
    }
}

impl State {
    /// The number before the oldest one kept: who is there has missed nothing.
    fn before_kept(&self) -> u64 {
        self.kept.front().map_or(self.seq, |e| e.seq - 1)
    }
}

/// An event as `text/event-stream` has it. `data` is JSON of ours, which has
/// no line breaks in it.
pub(crate) fn write(epoch: &str, seq: u64, name: &str, data: &str) -> Bytes {
    format!("id: {epoch}.{seq}\nevent: {name}\ndata: {data}\n\n").into()
}

/// Adds `event` to what waits, into one like it that waits already when that
/// says the same or more. Things to be told of (new mail, reminders) stay one
/// by one.
fn merge(waiting: &mut Vec<EngineEvent>, event: EngineEvent) {
    use EngineEvent as E;
    for old in waiting.iter_mut() {
        if newest_counts(old, &event) {
            *old = event;
            return;
        }
        match (old, &event) {
            (
                E::MailChanged {
                    account_id: a,
                    folder_ids,
                    thread_ids,
                },
                E::MailChanged {
                    account_id: b,
                    folder_ids: more_folders,
                    thread_ids: more_threads,
                },
            ) if a == b
                // Without any it means that nobody can say which. That is told
                // beside those that are known, which would be lost in it.
                && thread_ids.is_empty() == more_threads.is_empty()
                && thread_ids.len() + more_threads.len() <= IDS =>
            {
                add(folder_ids, more_folders);
                add(thread_ids, more_threads);
                return;
            }
            (
                E::CalendarChanged { calendar_ids: ids },
                E::CalendarChanged { calendar_ids: more },
            )
            | (E::ContactsChanged { book_ids: ids }, E::ContactsChanged { book_ids: more })
            | (E::TasksChanged { list_ids: ids }, E::TasksChanged { list_ids: more }) => {
                add(ids, more);
                return;
            }
            _ => {}
        }
    }
    waiting.push(event);
}

/// Whether two events are about the same, so that the newer one says it all.
fn newest_counts(old: &EngineEvent, new: &EngineEvent) -> bool {
    use EngineEvent as E;
    match (old, new) {
        (E::AccountsChanged, E::AccountsChanged) | (E::OutboxChanged, E::OutboxChanged) => true,
        (E::FoldersChanged { account_id: a }, E::FoldersChanged { account_id: b })
        | (E::SyncStatus { account_id: a, .. }, E::SyncStatus { account_id: b, .. })
        | (E::ImportProgress { folder_id: a, .. }, E::ImportProgress { folder_id: b, .. })
        | (E::ExportProgress { folder_id: a, .. }, E::ExportProgress { folder_id: b, .. }) => {
            a == b
        }
        // Whoever wrote it does not have to look at it again. Everybody else has.
        (
            E::DraftChanged {
                draft_id: a,
                writer: by,
            },
            E::DraftChanged {
                draft_id: b,
                writer: now,
            },
        ) => a == b && by == now,
        _ => false,
    }
}

/// Adds the ids that are new. No ids at all mean every one, and stay so.
fn add(ids: &mut Vec<i64>, more: &[i64]) {
    if ids.is_empty() || more.is_empty() {
        ids.clear();
        return;
    }
    for id in more {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(account_id: i64, folders: &[i64], threads: &[i64]) -> EngineEvent {
        EngineEvent::MailChanged {
            account_id,
            folder_ids: folders.into(),
            thread_ids: threads.into(),
        }
    }

    fn text(next: Next) -> (u64, String) {
        match next {
            Next::Events(seq, text) => (seq, String::from_utf8(text.to_vec()).unwrap()),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_of_a_burst_goes_at_once_and_the_rest_as_one() {
        let hub = Hub::new(Handle::current());
        let mut news = hub.news();
        hub.engine(mail(1, &[1], &[10]));
        let (at, first) = text(hub.read(0));
        assert_eq!(at, 1);
        assert_eq!(
            first,
            format!(
                "id: {}.1\nevent: engine\ndata: {{\"type\":\"mailChanged\",\"accountId\":1,\"folderIds\":[1],\"threadIds\":[10]}}\n\n",
                hub.epoch()
            )
        );
        for thread in 11..100 {
            hub.engine(mail(1, &[1, 2], &[thread]));
        }
        hub.engine(mail(2, &[9], &[1]));
        assert_eq!(hub.read(1), Next::Nothing);
        news.mark_unchanged();
        news.changed().await.unwrap();
        let (at, rest) = text(hub.read(1));
        assert_eq!(at, 3, "one event for each account: {rest}");
        assert!(rest.contains("\"folderIds\":[1,2]") && rest.contains(",99]"));
    }

    #[test]
    fn merging_loses_nothing_that_matters() {
        let mut waiting = Vec::new();
        for event in [
            EngineEvent::TasksChanged { list_ids: vec![1] },
            EngineEvent::TasksChanged { list_ids: vec![] },
            EngineEvent::TasksChanged { list_ids: vec![2] },
            EngineEvent::CalendarChanged {
                calendar_ids: vec![1],
            },
            EngineEvent::CalendarChanged {
                calendar_ids: vec![2, 1],
            },
            EngineEvent::FollowUpDue {
                thread_id: 1,
                subject: "a".into(),
            },
            EngineEvent::FollowUpDue {
                thread_id: 1,
                subject: "a".into(),
            },
        ] {
            merge(&mut waiting, event);
        }
        let json = serde_json::to_value(&waiting).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                // Every list, and it stays every list.
                { "type": "tasksChanged", "listIds": [] },
                { "type": "calendarChanged", "calendarIds": [1, 2] },
                { "type": "followUpDue", "threadId": 1, "subject": "a" },
                { "type": "followUpDue", "threadId": 1, "subject": "a" },
            ])
        );
        // Conversations are never cut from an event: a second one starts.
        let mut waiting = vec![mail(1, &[1], &(0..400).collect::<Vec<_>>())];
        merge(&mut waiting, mail(1, &[1], &(400..700).collect::<Vec<_>>()));
        assert_eq!(waiting.len(), 2);
    }

    /// The interface reads a list again when it is named or nothing is, and
    /// the open conversation when it is named.
    #[test]
    fn mail_that_changed_somewhere_is_not_taken_for_mail_that_is_named() {
        let mut waiting = Vec::new();
        for event in [
            mail(1, &[3], &[812]),
            mail(1, &[], &[]),
            mail(1, &[4], &[900]),
            mail(1, &[5], &[]),
            mail(1, &[], &[812, 7]),
            mail(1, &[6], &[8]),
        ] {
            merge(&mut waiting, event);
        }
        let json = serde_json::to_value(&waiting).unwrap();
        let mail = |threads: serde_json::Value| {
            serde_json::json!({
                "type": "mailChanged", "accountId": 1, "folderIds": [], "threadIds": threads,
            })
        };
        assert_eq!(
            json,
            serde_json::json!([
                mail(serde_json::json!([812, 900, 7, 8])),
                mail(serde_json::json!([]))
            ])
        );
    }

    #[tokio::test]
    async fn who_comes_back_gets_what_was_missed_or_is_told_that_it_is_gone() {
        let hub = Hub::new(Handle::current());
        let id = |seq: u64| format!("{}.{seq}", hub.epoch());
        let say = |n: u64| hub.publish("setting", &serde_json::json!({ "key": n }));
        (1..=10).for_each(say);
        assert_eq!(hub.resume(&id(7)), Some(7));
        let (at, missed) = text(hub.read(7));
        assert_eq!((at, missed.matches("event: setting").count()), (10, 3));
        assert_eq!(hub.resume(&id(10)), Some(10));
        assert_eq!(hub.resume(&id(11)), None, "a number that never was");
        assert_eq!(hub.resume("0123456789abcdef.7"), None, "another opening");
        for odd in [
            "",
            ".",
            "7",
            "x.7",
            &format!("{}.-1", hub.epoch()),
            &id(7)[..17],
        ] {
            assert_eq!(hub.resume(odd), None, "{odd}");
        }

        // The buffer is bounded by number and by size.
        (11..=2000).for_each(say);
        assert_eq!(hub.resume(&id(10)), None);
        assert_eq!(hub.read(10), Next::Gone);
        assert_eq!(
            hub.resume(&id(2000 - KEPT as u64)),
            Some(2000 - KEPT as u64)
        );
        let big = "x".repeat(50_000);
        for _ in 0..10 {
            hub.publish("setting", &serde_json::json!({ "value": big }));
        }
        assert!(hub.state.lock().bytes <= KEPT_BYTES);
        assert_eq!(hub.read(2000), Next::Gone);

        // At rest nothing is kept, and who heard all of it goes on.
        hub.rest();
        assert_eq!(hub.resume(&id(2010)), Some(2010));
        assert_eq!(hub.resume(&id(2009)), None);
        say(1);
        assert_eq!(text(hub.read(2010)).0, 2011);
    }
}
