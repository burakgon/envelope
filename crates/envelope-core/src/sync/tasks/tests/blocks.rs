//! The time of a Google task: read from its block in the calendar, given to
//! it there, and kept here where Google has none. The mock is Google as
//! people with real accounts found it to be (see [`crate::sync::tasks::google`]).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::db::calendar as cdb;
use crate::sync::calendar;

const TASKS: &str = "/tasks/v1/lists/L1/tasks";
const EVENTS: &str = "/calendar/v3/calendars/alex@example.com/events";

/// Tasks and calendar of an account, as Google keeps them.
#[derive(Default)]
struct Google {
    tasks: BTreeMap<String, Value>,
    events: BTreeMap<String, Value>,
    /// Counts the changes, and stands for the time of each.
    clock: i64,
    /// Blocks can't be moved.
    refuses: bool,
    /// The day of a task follows its block only when this many of its writes
    /// came after the move.
    slow: bool,
    late: Vec<(String, String)>,
}

fn merge(into: &mut Value, changes: &Value) {
    for (key, value) in changes.as_object().expect("an object") {
        into[key] = value.clone();
    }
}

impl Google {
    fn touch(&mut self) -> String {
        self.clock += 1;
        let at = Utc.with_ymd_and_hms(2026, 10, 28, 12, 0, 0).unwrap();
        (at + Duration::seconds(self.clock)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    fn put_task(&mut self, id: &str, title: &str, due: Option<NaiveDate>) {
        let updated = self.touch();
        let task = json!({
            "kind": "tasks#task", "id": id, "etag": format!("\"{}\"", self.clock), "title": title,
            "updated": updated, "position": format!("{:020}", self.clock), "status": "needsAction",
            "due": due.map(|d| format!("{d}T00:00:00.000Z")),
            "webViewLink": format!("https://tasks.google.com/task/web-{id}?sa=6"),
        });
        self.tasks.insert(id.into(), task);
    }

    fn change_task(&mut self, id: &str, changes: &Value) {
        let updated = self.touch();
        let etag = format!("\"{}\"", self.clock);
        let task = self.tasks.get_mut(id).expect("a task");
        merge(task, changes);
        merge(task, &json!({ "updated": updated, "etag": etag }));
    }

    /// Gives a task a start and an end in Google Calendar.
    fn put_block(&mut self, id: &str, start: i64, minutes: i64) {
        let time = |ms: i64| Utc.timestamp_millis_opt(ms).unwrap().to_rfc3339();
        self.touch();
        let event = json!({
            "id": format!("b{id}"), "iCalUID": format!("b{id}@google.com"),
            "etag": format!("\"{}\"", self.clock), "status": "confirmed",
            "eventType": "focusTime", "summary": self.tasks[id]["title"], "transparency": "transparent",
            "description": format!("Başlık, açıklama veya eklerde yapılan değişiklikler kaydedilmez. \
                <a href=\"https://tasks.google.com/task/web-{id}\">https://tasks.google.com/task/web-{id}</a>"),
            "start": { "dateTime": time(start) }, "end": { "dateTime": time(start + minutes * 60_000) },
            "organizer": { "email": "alex@example.com", "self": true },
            "reminders": { "useDefault": true }, "clock": self.clock,
        });
        self.events.insert(format!("b{id}"), event);
    }

    /// The block goes, and the task is one for the whole day.
    fn drop_block(&mut self, id: &str) {
        self.touch();
        let clock = self.clock;
        if let Some(event) = self.events.get_mut(&format!("b{id}")) {
            merge(event, &json!({ "status": "cancelled", "clock": clock }));
        }
    }

    fn patch_task(&mut self, id: &str, changes: &Value) -> Value {
        // The day a moved block gave its task arrives after this write, which
        // puts the block back to the day the task still has.
        if let Some(at) = self.late.iter().position(|(task, _)| task == id) {
            let (_, was) = self.late.remove(at);
            let clock = self.clock + 1;
            let event = self.events.get_mut(&format!("b{id}")).expect("a block");
            let back = serde_json::from_str::<Value>(&was).expect("times");
            merge(event, &back);
            merge(event, &json!({ "clock": clock }));
        }
        if changes.get("due").is_some() {
            self.drop_block(id);
        }
        self.change_task(id, changes);
        self.tasks[id].clone()
    }

    fn patch_event(&mut self, event: &str, changes: &Value) -> ResponseTemplate {
        if self.refuses {
            return ResponseTemplate::new(403).set_body_json(json!({ "error": {
                "code": 403, "message": "Forbidden",
                "errors": [{ "domain": "calendar", "reason": "forbiddenForNonOrganizer" }]
            }}));
        }
        let keys: Vec<&String> = changes.as_object().expect("an object").keys().collect();
        assert_eq!(keys, ["end", "start"], "nothing else is kept");
        self.touch();
        let clock = self.clock;
        let id = event.trim_start_matches('b').to_owned();
        let stored = self.events.get_mut(event).expect("an event");
        let was = json!({ "start": stored["start"], "end": stored["end"] });
        merge(stored, changes);
        merge(
            stored,
            &json!({ "clock": clock, "etag": format!("\"{clock}\"") }),
        );
        let answer = stored.clone();
        let start = answer["start"]["dateTime"].as_str().expect("a time");
        let day = format!("{}T00:00:00.000Z", &start[..10]);
        if self.slow {
            self.late.push((id, was.to_string()));
        } else {
            self.change_task(&id, &json!({ "due": day }));
        }
        ResponseTemplate::new(200).set_body_json(answer)
    }
}

struct World {
    fx: Fixture,
    account: AccountRow,
    google: Arc<Mutex<Google>>,
    server: MockServer,
    /// How many requests [`World::written`] has told of.
    told: Mutex<usize>,
}

impl World {
    async fn new() -> World {
        let server = MockServer::start().await;
        let google = Arc::new(Mutex::new(Google::default()));
        let answer = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        let list = json!({ "kind": "tasks#taskList", "id": "L1", "title": "My Tasks" });
        let calendar = json!({ "id": "alex@example.com", "summary": "Alex", "primary": true,
            "accessRole": "owner", "selected": true, "defaultReminders": [{ "method": "popup", "minutes": 10 }] });
        for (at, body) in [
            ("/tasks/v1/users/@me/lists", json!({ "items": [list] })),
            ("/tasks/v1/users/@me/lists/@default", list.clone()),
            (
                "/calendar/v3/users/me/calendarList",
                json!({ "items": [calendar] }),
            ),
            (
                "/calendar/v3/users/me/calendarList/alex@example.com",
                calendar.clone(),
            ),
            ("/calendar/v3/colors", json!({})),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(answer(body))
                .mount(&server)
                .await;
        }
        let part = |request: &Request| {
            let last = request.url.path_segments().and_then(|mut p| p.next_back());
            last.expect("an id").to_owned()
        };
        let body =
            |request: &Request| serde_json::from_slice::<Value>(&request.body).expect("json");
        let of = |request: &Request, name: &str| {
            let found = request.url.query_pairs().find(|(k, _)| k == name);
            found.map(|(_, v)| v.into_owned())
        };
        let store = google.clone();
        Mock::given(method("GET"))
            .and(path(TASKS))
            .respond_with(move |request: &Request| {
                let since = of(request, "updatedMin").unwrap_or_default();
                let google = store.lock();
                // The overlap of a minute brings what changed just before again.
                let new = |t: &&Value| since.is_empty() || t["updated"].as_str() >= Some(&since);
                let tasks: Vec<&Value> = google.tasks.values().filter(new).collect();
                ResponseTemplate::new(200)
                    .insert_header("Date", "Wed, 28 Oct 2026 12:00:00 GMT")
                    .set_body_json(json!({ "items": tasks }))
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("GET"))
            .and(path_regex(format!("^{TASKS}/[^/]+$")))
            .respond_with(move |request: &Request| {
                answer(store.lock().tasks[&part(request)].clone())
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("PATCH"))
            .and(path_regex(format!("^{TASKS}/[^/]+$")))
            .respond_with(move |request: &Request| {
                answer(store.lock().patch_task(&part(request), &body(request)))
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("POST"))
            .and(path(TASKS))
            .respond_with(move |request: &Request| {
                let mut google = store.lock();
                let id = format!("n{}", google.clock);
                let task = body(request);
                google.put_task(&id, task["title"].as_str().expect("a title"), None);
                google.change_task(&id, &task);
                answer(google.tasks[&id].clone())
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("DELETE"))
            .and(path_regex(format!("^{TASKS}/[^/]+$")))
            .respond_with(move |request: &Request| {
                let mut google = store.lock();
                google.change_task(&part(request), &json!({ "deleted": true }));
                google.drop_block(&part(request));
                ResponseTemplate::new(204)
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("GET"))
            .and(path(EVENTS))
            .respond_with(move |request: &Request| {
                let since: Option<i64> = of(request, "syncToken").map(|t| t.parse().unwrap());
                let google = store.lock();
                let new = |e: &&Value| match since {
                    Some(since) => e["clock"].as_i64() > Some(since),
                    None => e["status"] != "cancelled",
                };
                let events: Vec<&Value> = google.events.values().filter(new).collect();
                answer(json!({ "items": events, "nextSyncToken": google.clock.to_string() }))
            })
            .mount(&server)
            .await;
        let store = google.clone();
        Mock::given(method("PATCH"))
            .and(path_regex(format!("^{EVENTS}/[^/]+$")))
            .respond_with(move |request: &Request| {
                store.lock().patch_event(&part(request), &body(request))
            })
            .mount(&server)
            .await;
        let fx = fixture();
        *fx.engine.api_base.lock() = Some(server.uri());
        // The rounds of the test are the only ones, so that the account can
        // be one that is in use: only those are shown.
        fx.engine.end_background().await;
        let scope = "https://www.googleapis.com/auth/tasks";
        let account = oauth_account(&fx, AccountKind::Gmail, scope);
        let enable =
            |tx: &rusqlite::Transaction<'_>| Ok(tx.execute("UPDATE accounts SET enabled = 1", [])?);
        fx.engine.db.write(enable).expect("enabled");
        let account = fx.engine.account_row(account.id).expect("account row");
        World {
            fx,
            account,
            google,
            server,
            told: Mutex::default(),
        }
    }

    async fn sync_tasks(&self) {
        let engine = &self.fx.engine;
        let service = crate::sync::tasks::google::Google::connect(engine, &self.account);
        let service = service.expect("a service");
        for list in self.lists() {
            retry_now(&self.fx, list.id);
        }
        sync_account(engine, &self.account, &service, true)
            .await
            .expect("tasks");
    }

    async fn sync_calendar(&self) {
        calendar::sync_account(&self.fx.engine, &self.account)
            .await
            .expect("calendar");
    }

    fn lists(&self) -> Vec<ListRow> {
        let id = self.account.id;
        self.fx
            .engine
            .db
            .read(|c| tdb::account_lists(c, id))
            .expect("lists")
    }

    /// The task called so, as the interface has it.
    async fn task(&self, title: &str) -> Task {
        let list = TaskView::List(self.lists()[0].id);
        let tasks = self.fx.engine.tasks_query(list, true).await.expect("tasks");
        let mut found = tasks.into_iter().filter(|t| t.title == title);
        found.next_back().expect("a task called so")
    }

    async fn change(&self, task: &Task, change: impl FnOnce(&mut TaskInput)) -> Task {
        let mut input = input(task.list_id, &task.title);
        change(&mut input);
        let changed = self.fx.engine.update_task(task.id, input).await;
        changed.expect("changed")
    }

    /// What was written to Google since the last look: verb, id and body.
    async fn written(&self) -> Vec<(String, String, Value)> {
        let requests = self.server.received_requests().await.expect("requests");
        let before = std::mem::replace(&mut *self.told.lock(), requests.len());
        let new = requests[before..].iter();
        let writes = new.filter(|r| r.method.as_str() != "GET");
        let told = writes.map(|r| {
            let id = r.url.path().rsplit('/').next().unwrap_or_default();
            let body = serde_json::from_slice(&r.body).unwrap_or_default();
            (r.method.to_string(), id.to_owned(), body)
        });
        told.collect()
    }

    /// The events of the calendar around `at`: title and task.
    fn events(&self, at: i64) -> Vec<(String, Option<i64>)> {
        let around = (at - 86_400_000, at + 86_400_000);
        let found = self.fx.engine.occurrences(around.0, around.1);
        let found = found.expect("occurrences").into_iter();
        found.map(|o| (o.title, o.task_id)).collect()
    }

    fn block_start(&self, id: &str) -> i64 {
        let google = self.google.lock();
        let start = google.events[&format!("b{id}")]["start"]["dateTime"].clone();
        let start = chrono::DateTime::parse_from_rfc3339(start.as_str().unwrap_or_default());
        start.map(|at| at.timestamp_millis()).unwrap_or_else(|_| {
            // As Envelope writes it: local, with the zone beside it.
            let at = google.events[&format!("b{id}")]["start"]["dateTime"].clone();
            let local =
                chrono::NaiveDateTime::parse_from_str(at.as_str().unwrap(), "%Y-%m-%dT%H:%M:%S");
            let zone = system_time_zone().from_local_datetime(&local.expect("a local time"));
            zone.earliest().expect("a time").timestamp_millis()
        })
    }
}

fn due(task: &Task) -> (Option<&str>, Option<i64>, Option<i64>, bool) {
    (
        task.due_date.as_deref(),
        task.due_at,
        task.minutes,
        task.in_calendar,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_has_the_time_of_its_block() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    let (date, at) = (day(monday), local_at(monday, 15));
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_task("b", "Water the plants", Some(monday));
        google.put_block("a", at, 45);
    }
    // The calendar first: nothing says yet that the event is a task's.
    w.sync_calendar().await;
    assert_eq!(w.events(at), [("Draft the newsletter".into(), None)]);
    w.sync_tasks().await;
    let task = w.task("Draft the newsletter").await;
    assert_eq!(due(&task), (Some(&*date), Some(at), Some(45), true));
    assert!(!task.pending, "nothing to upload");
    let plain = w.task("Water the plants").await;
    assert_eq!(due(&plain), (Some(&*date), None, None, false));
    assert_eq!(
        w.events(at),
        [("Draft the newsletter".into(), Some(task.id))],
        "the event says that it is shown as a task"
    );
    let told = w.fx.events.0.lock().iter().any(
        |e| matches!(e, EngineEvent::CalendarChanged { calendar_ids } if !calendar_ids.is_empty()),
    );
    assert!(told, "whoever shows the event looks again");

    // It moves in Google Calendar, and the day of the task goes along.
    let later = local_at(monday + Duration::days(1), 9);
    {
        let mut google = w.google.lock();
        google.put_block("a", later, 30);
        let next = monday + Duration::days(1);
        google.change_task("a", &json!({ "due": format!("{next}T00:00:00.000Z") }));
    }
    w.sync_calendar().await;
    let moved = w.task("Draft the newsletter").await;
    let next = day(monday + Duration::days(1));
    assert_eq!(due(&moved), (Some(&*next), Some(later), Some(30), true));
    w.sync_tasks().await;
    assert_eq!(due(&w.task("Draft the newsletter").await), due(&moved));

    // Its time is taken away there: a task for the whole day.
    w.google.lock().drop_block("a");
    w.sync_calendar().await;
    let plain = w.task("Draft the newsletter").await;
    assert_eq!(due(&plain), (Some(&*next), None, None, false));
    assert_eq!(w.events(later), []);
    assert_eq!(w.written().await, [], "all of it was only read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_time_goes_to_the_block() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    let at = local_at(monday, 15);
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_block("a", at, 45);
    }
    w.sync_tasks().await;
    w.sync_calendar().await;
    let task = w.task("Draft the newsletter").await;
    assert_eq!(task.due_at, Some(at));

    // Two days on, an hour later and longer.
    let (there, to) = (
        day(monday + Duration::days(2)),
        local_at(monday + Duration::days(2), 16),
    );
    let task = w
        .change(&task, |t| {
            t.due_at = Some(Some(to));
            t.minutes = Some(Some(60));
        })
        .await;
    assert_eq!(due(&task), (Some(&*there), Some(to), Some(60), true));
    assert!(task.pending);
    w.sync_tasks().await;
    let written = w.written().await;
    assert_eq!(written.len(), 1, "the day is not written: {written:?}");
    assert_eq!((&*written[0].0, &*written[0].1), ("PATCH", "ba"));
    assert_eq!(w.block_start("a"), to);
    let task = w.task("Draft the newsletter").await;
    assert_eq!(due(&task), (Some(&*there), Some(to), Some(60), true));
    assert!(!task.pending);
    // What Google says of it later is the same.
    w.sync_calendar().await;
    w.sync_tasks().await;
    assert_eq!(w.task("Draft the newsletter").await, task);

    // A new title goes to the task, which has it carried to the block.
    let task = w
        .change(&task, |t| t.title = "Send the newsletter".into())
        .await;
    w.sync_tasks().await;
    let title = json!({ "title": "Send the newsletter" });
    assert_eq!(w.written().await, [("PATCH".into(), "a".into(), title)]);
    assert_eq!(w.task(&task.title).await.due_at, Some(to));

    // The day alone takes the time away there as well.
    let task = w.change(&task, |t| t.due_at = Some(None)).await;
    assert_eq!(due(&task), (Some(&*there), None, None, false));
    w.sync_tasks().await;
    let day = json!({ "due": format!("{there}T00:00:00.000Z") });
    assert_eq!(w.written().await, [("PATCH".into(), "a".into(), day)]);
    w.sync_calendar().await;
    assert_eq!(w.events(to), []);
    let task = w.task(&task.title).await;
    assert_eq!(due(&task), (Some(&*there), None, None, false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_was_put_back_moves_again() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_block("a", local_at(monday, 15), 45);
        google.slow = true;
    }
    w.sync_tasks().await;
    w.sync_calendar().await;
    let task = w.task("Draft the newsletter").await;
    let to = local_at(monday + Duration::days(2), 16);
    let task = w.change(&task, |t| t.due_at = Some(Some(to))).await;
    w.sync_tasks().await;
    // The title changes before the day has followed: Google puts the block back.
    w.change(&task, |t| t.title = "Send the newsletter".into())
        .await;
    w.sync_tasks().await;
    assert_eq!(w.block_start("a"), to);
    w.sync_calendar().await;
    let task = w.task("Send the newsletter").await;
    assert_eq!((task.due_at, task.in_calendar), (Some(to), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_time_that_google_does_not_take_stays_here() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_block("a", local_at(monday, 15), 45);
        google.refuses = true;
    }
    w.sync_tasks().await;
    w.sync_calendar().await;
    let task = w.task("Draft the newsletter").await;
    // The same day: what Google has is left as it is.
    let at = local_at(monday, 17);
    w.change(&task, |t| t.due_at = Some(Some(at))).await;
    w.sync_tasks().await;
    let written = w.written().await;
    assert_eq!(written.len(), 1, "{written:?}");
    let task = w.task("Draft the newsletter").await;
    assert_eq!((task.due_at, task.in_calendar), (Some(at), false));
    // Another day is the task's to have.
    let next = monday + Duration::days(1);
    w.change(&task, |t| t.due_at = Some(Some(local_at(next, 17))))
        .await;
    w.sync_tasks().await;
    let written = w.written().await;
    let day_there = json!({ "due": format!("{next}T00:00:00.000Z") });
    assert_eq!(written[1], ("PATCH".into(), "a".into(), day_there));
    w.sync_calendar().await;
    w.sync_tasks().await;
    let task = w.task("Draft the newsletter").await;
    let expected = (Some(&*day(next)), Some(local_at(next, 17)), Some(45), false);
    assert_eq!(due(&task), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_time_given_here_stays_with_the_task() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    w.google.lock().put_task("a", "Call Maya", Some(monday));
    w.sync_tasks().await;
    let task = w.task("Call Maya").await;
    let at = local_at(monday, 11);
    let task = w.change(&task, |t| t.due_at = Some(Some(at))).await;
    assert_eq!(due(&task), (Some(&*day(monday)), Some(at), None, false));
    assert!(!task.pending, "Google has no place for it");
    let task = w.change(&task, |t| t.minutes = Some(Some(90))).await;
    w.sync_tasks().await;
    assert_eq!(w.written().await, []);

    // Whatever else changes, here or there, the time stays…
    let task = w
        .change(&task, |t| t.notes = Some("About the offer".into()))
        .await;
    w.sync_tasks().await;
    let notes = json!({ "notes": "About the offer" });
    assert_eq!(w.written().await, [("PATCH".into(), "a".into(), notes)]);
    let change = json!({ "title": "Call Maya back" });
    w.google.lock().change_task("a", &change);
    w.sync_tasks().await;
    let task_now = w.task("Call Maya back").await;
    assert_eq!(
        due(&task_now),
        (Some(&*day(monday)), Some(at), Some(90), false)
    );
    assert_eq!(task_now.id, task.id);

    // …and goes along to another day.
    let next = monday + Duration::days(3);
    let change = json!({ "due": format!("{next}T00:00:00.000Z") });
    w.google.lock().change_task("a", &change);
    w.sync_tasks().await;
    let task = w.task("Call Maya back").await;
    let moved = local_at(next, 11);
    assert_eq!(
        due(&task),
        (Some(&*day(next)), Some(moved), Some(90), false)
    );
    let back = w.change(&task, |t| t.due_at = Some(Some(at))).await;
    assert!(back.pending, "another day");
    w.sync_tasks().await;
    let monday_there = json!({ "due": format!("{monday}T00:00:00.000Z") });
    assert_eq!(
        w.written().await,
        [("PATCH".into(), "a".into(), monday_there)]
    );
    assert_eq!(w.task("Call Maya back").await.due_at, Some(at));

    // A start and an end in Google Calendar count from then on.
    let there = local_at(monday, 13);
    w.google.lock().put_block("a", there, 30);
    w.sync_calendar().await;
    let task = w.task("Call Maya back").await;
    assert_eq!(
        due(&task),
        (Some(&*day(monday)), Some(there), Some(30), true)
    );

    // Without a day there is no time.
    w.google.lock().change_task("a", &json!({ "due": null }));
    w.google.lock().drop_block("a");
    w.sync_calendar().await;
    w.sync_tasks().await;
    assert_eq!(
        due(&w.task("Call Maya back").await),
        (None, None, None, false)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repeating_task_keeps_its_time() {
    let w = World::new().await;
    let monday = today() + Duration::days(1);
    w.google
        .lock()
        .put_task("a", "Take out the bins", Some(monday));
    w.google
        .lock()
        .put_task("b", "Something else", Some(monday));
    w.sync_tasks().await;
    let task = w.task("Take out the bins").await;
    let at = local_at(monday, 20);
    w.change(&task, |t| {
        t.due_at = Some(Some(at));
        t.minutes = Some(Some(15));
    })
    .await;
    // Google makes a new task for the next time.
    let next = monday + Duration::days(7);
    {
        let mut google = w.google.lock();
        google.put_task("c", "Take out the bins", Some(next));
        google.put_task("d", "Something new", Some(next));
    }
    w.sync_tasks().await;
    let open = w.task("Take out the bins").await;
    assert_eq!(due(&open), (Some(&*day(next)), None, None, false));
    w.google.lock().tasks.remove("c");
    let done = json!({ "status": "completed", "completed": "2026-10-28T12:00:00.000Z" });
    w.google.lock().change_task("a", &done);
    w.sync_tasks().await;
    w.google
        .lock()
        .put_task("e", "Take out the bins", Some(next));
    w.sync_tasks().await;
    let rows = w.fx.rows(w.lists()[0].id);
    let time_of = |id: &str| {
        let row = rows.iter().find(|r| r.remote_id.as_deref() == Some(id));
        row.map(|r| (r.due_at, r.minutes))
    };
    assert_eq!(
        time_of("c"),
        Some((None, None)),
        "the one before was still to do"
    );
    assert_eq!(time_of("e"), Some((Some(local_at(next, 20)), Some(15))));
    assert_eq!(time_of("d"), Some((None, None)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_time_of_a_task_is_changed_and_deleted_with_it() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    let at = local_at(monday, 15);
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_block("a", at, 45);
        // An event of the person's own that has a link to the task.
        let mut own = google.events["ba"].clone();
        merge(
            &mut own,
            &json!({ "id": "own", "iCalUID": "own@google.com", "eventType": "default",
            "summary": "Newsletter, with Maya" }),
        );
        google.events.insert("own".into(), own);
    }
    w.sync_tasks().await;
    w.sync_calendar().await;
    let task = w.task("Draft the newsletter").await;
    let mut events = w.events(at);
    events.sort();
    let block = ("Draft the newsletter".to_owned(), Some(task.id));
    let own = ("Newsletter, with Maya".to_owned(), None);
    assert_eq!(events, [block, own.clone()]);
    let found =
        w.fx.engine
            .occurrences(at - 1, at + 1)
            .expect("occurrences");
    let block = found
        .iter()
        .find(|o| o.task_id.is_some())
        .expect("the block");
    let detail =
        w.fx.engine
            .event_detail(block.event_id, None)
            .expect("detail");
    assert_eq!(detail.occurrence.task_id, Some(task.id));
    use crate::calendar::EditScope;
    let engine = &w.fx.engine;
    let moved = engine.move_event(block.event_id, None, EditScope::This, at, at + 1);
    assert!(matches!(moved.await, Err(Error::Invalid(m)) if m.contains("task")));
    let deleted = engine.delete_event(block.event_id, None, EditScope::This);
    assert!(matches!(deleted.await, Err(Error::Invalid(m)) if m.contains("task")));

    // Reminders of the event stay quiet: the task has its own.
    let before = w.fx.events.0.lock().len();
    engine.check_reminders(at - 700_000).expect("reminders");
    engine.check_reminders(at - 500_000).expect("reminders");
    let quiet = w.fx.events.0.lock()[before..]
        .iter()
        .all(|e| !matches!(e, EngineEvent::Reminder { title, .. } if title.starts_with("Draft")));
    assert!(quiet);
    engine.notify_due_tasks(at + 1000).expect("due");
    let due = w.fx.events.0.lock()[before..]
        .iter()
        .any(|e| matches!(e, EngineEvent::TaskDue { task_id, .. } if *task_id == task.id));
    assert!(due);

    engine.delete_task(task.id).await.expect("deleted");
    w.sync_tasks().await;
    assert_eq!(
        w.events(at),
        std::slice::from_ref(&own),
        "it does not show up as an event"
    );
    w.sync_calendar().await;
    assert_eq!(w.events(at), [own]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_of_the_time_zone_is_no_change_of_the_day() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    w.google.lock().put_task("a", "Call Maya", Some(monday));
    w.sync_tasks().await;
    let task = w.task("Call Maya").await;
    let late = local_at(monday, 23) + 30 * 60_000;
    w.change(&task, |t| t.due_at = Some(Some(late))).await;
    let far = chrono_tz::Tz::Pacific__Kiritimati;
    let engine = &w.fx.engine;
    engine
        .db
        .write(|tx| tdb::redo_due_days(tx, far))
        .expect("days");
    let row = w.fx.row(task.id);
    let next = crate::tasks::day_in(late, far);
    assert_eq!(row.due_date.as_deref(), Some(&*next));
    assert_eq!(row.service_day(), Some(&*day(monday)));
    let task = w.task("Call Maya").await;
    w.change(&task, |t| t.notes = Some("Soon".into())).await;
    w.sync_tasks().await;
    let notes = json!({ "notes": "Soon" });
    assert_eq!(w.written().await, [("PATCH".into(), "a".into(), notes)]);
    let row = w.fx.row(task.id);
    assert_eq!(
        (row.due_at, row.due_date.as_deref()),
        (Some(late), Some(&*next))
    );
    engine
        .db
        .write(|tx| tdb::redo_due_days(tx, system_time_zone()))
        .expect("days");
    let row = w.fx.row(task.id);
    assert_eq!(
        (row.due_date.as_deref(), row.day_there),
        (Some(&*day(monday)), None)
    );
}

/// A calendar that was read before Envelope knew of blocks is read again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocks_that_are_here_already_are_found() {
    let w = World::new().await;
    let monday = today() + Duration::days(5);
    let at = local_at(monday, 15);
    {
        let mut google = w.google.lock();
        google.put_task("a", "Draft the newsletter", Some(monday));
        google.put_block("a", at, 45);
    }
    w.sync_calendar().await;
    w.sync_tasks().await;
    let engine = &w.fx.engine;
    let calendar =
        |c: &rusqlite::Connection| Ok(cdb::account_calendars(c, w.account.id)?.remove(0));
    assert!(
        engine
            .db
            .read(calendar)
            .unwrap()
            .sync_state
            .cursor
            .is_some()
    );
    // As a database from before has it.
    engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "UPDATE tasks SET web_id = NULL, block = NULL, due_at = NULL, minutes = NULL;
                 UPDATE events SET task = NULL, provider_data = json_remove(provider_data, '$.task');",
            )?;
            crate::db::blocks::fill(tx)
        })
        .expect("filled");
    assert!(
        engine
            .db
            .read(calendar)
            .unwrap()
            .sync_state
            .cursor
            .is_none()
    );
    assert_eq!(w.task("Draft the newsletter").await.due_at, None);
    w.sync_calendar().await;
    let task = w.task("Draft the newsletter").await;
    assert_eq!((task.due_at, task.in_calendar), (Some(at), true));
}
