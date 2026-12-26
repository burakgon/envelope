//! Kills the server under load, again and again, and starts it with its disk
//! or with an empty one. What a device was told is done must be there, no mail
//! may go out twice, databases must be whole, and nobody signed out.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::letters::Dice;
use crate::person::{Device, Person, Site, inbox};
use crate::place::{IMAP, Place, SMTP};
use crate::{Args, Failed, keys, micros};

/// Something a person did: what, to what, and when a device heard that it was
/// done.
#[derive(Clone, Debug)]
struct Change {
    person: usize,
    what: &'static str,
    of: String,
    now: String,
    confirmed: Option<i64>,
}

type Journal = Arc<Mutex<Vec<Change>>>;

struct Asked<'a>(&'a Journal, usize);

impl<'a> Asked<'a> {
    fn new(
        journal: &'a Journal,
        person: usize,
        what: &'static str,
        of: String,
        now: String,
    ) -> Asked<'a> {
        let mut all = journal.lock().unwrap();
        all.push(Change {
            person,
            what,
            of,
            now,
            confirmed: None,
        });
        Asked(journal, all.len() - 1)
    }

    fn done(self) {
        self.0.lock().unwrap()[self.1].confirmed = Some(micros());
    }
}

/// What a person's mailbox says now.
#[derive(Default, Clone)]
struct Seen {
    state: HashMap<(&'static str, String), String>,
}

/// A conversation. Its id changes when an older state of the mailbox comes
/// back and syncing finds it in another folder; the rest does not.
#[derive(Clone)]
struct Thing {
    id: i64,
    name: String,
}

impl Thing {
    fn of(row: &Value) -> Option<Thing> {
        let name = format!(
            "{} {}",
            row["lastDate"],
            row["subject"].as_str().unwrap_or_default()
        );
        Some(Thing {
            id: row["id"].as_i64()?,
            name,
        })
    }
}

/// Conversations whose star is turned on and off, and ones to archive.
#[derive(Clone, Default)]
struct Things {
    stars: Vec<Thing>,
    others: Vec<Thing>,
    inbox: i64,
}

/// Changes one thing after another until the server is gone.
async fn work(device: Device, things: Things, journal: Journal, seed: u64) {
    let person = device.person.n;
    let mut dice = Dice::new(&[person as u64, seed]);
    let mut on = HashMap::new();
    loop {
        let kind = dice.below(11);
        let result = match kind {
            0..4 => {
                let Thing { id, name } = things.stars[dice.below(things.stars.len())].clone();
                let flagged = !on.get(&id).copied().unwrap_or(false);
                on.insert(id, flagged);
                let asked = Asked::new(&journal, person, "star", name, flagged.to_string());
                let args = json!({ "threadIds": [id], "messageIds": [], "change": { "flagged": flagged } });
                device.call("set_flags", args).await.map(|_| asked.done())
            }
            4..7 => {
                let subject = format!("Draft {person} {}", micros());
                let asked = Asked::new(&journal, person, "draft", subject.clone(), "there".into());
                let args =
                    json!({ "id": null, "data": letter(&device, &subject), "upload": false });
                device.call("save_draft", args).await.map(|_| asked.done())
            }
            7 => {
                let subject = format!("Sent {person} {}", micros());
                let asked = Asked::new(&journal, person, "send", subject.clone(), "sent".into());
                let args = json!({ "draftId": null, "data": letter(&device, &subject), "delayMs": 0, "sendAt": null });
                device.call("send", args).await.map(|_| asked.done())
            }
            // Thinks better of it: this one must never go out.
            8 => {
                let subject = format!("Taken back {person} {}", micros());
                let args = json!({ "draftId": null, "data": letter(&device, &subject), "delayMs": 2500, "sendAt": null });
                match device.call("send", args).await {
                    Ok(id) => {
                        tokio::time::sleep(Duration::from_millis(dice.below(1500) as u64)).await;
                        let asked =
                            Asked::new(&journal, person, "cancel", subject, "cancelled".into());
                        device
                            .call("cancel_send", json!({ "outboxId": id }))
                            .await
                            .map(|_| asked.done())
                    }
                    Err(why) => Err(why),
                }
            }
            9 => {
                let Thing { id, name } = things.others[dice.below(things.others.len())].clone();
                let asked = Asked::new(&journal, person, "archive", name, "archived".into());
                let args =
                    json!({ "threadIds": [id], "source": null, "target": { "kind": "archive" } });
                device
                    .call("move_threads", args)
                    .await
                    .map(|_| asked.done())
            }
            _ => {
                let hue = dice.below(360).to_string();
                let asked =
                    Asked::new(&journal, person, "setting", "accentHue".into(), hue.clone());
                let args = json!({ "key": "accentHue", "value": hue.parse::<u32>().unwrap_or(0) });
                device
                    .call("settings_set", args)
                    .await
                    .map(|_| asked.done())
            }
        };
        if let Err(why) = result {
            // The server was killed; anything else it says is worth knowing.
            if !why.starts_with("no connection")
                && !why.starts_with("connection lost")
                && !why.starts_with("503")
            {
                println!("    person {person}: {why}");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(dice.below(150) as u64)).await;
    }
}

fn letter(device: &Device, subject: &str) -> Value {
    json!({
        "accountId": device.person.account, "to": [{ "name": null, "email": "somebody@mail.example" }], "cc": [], "bcc": [],
        "subject": subject, "html": "<p>Words worth keeping</p>", "attachments": [],
    })
}

/// Asks until there is an answer, for as long as opening a mailbox may take.
async fn patiently(device: &Device, command: &'static str, args: Value) -> Result<Value, String> {
    let start = Instant::now();
    loop {
        match device.call(command, args.clone()).await {
            Ok(value) => return Ok(value),
            Err(why) if start.elapsed() > Duration::from_secs(40) || why.starts_with("401") => {
                return Err(why);
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

async fn look(device: &Device, things: &mut Things) -> Result<Seen, String> {
    let mut seen = Seen::default();
    // New mail comes in front of them, so the list is read until all are found.
    let mut rows: HashMap<String, Value> = HashMap::new();
    let wanted = things.stars.iter().chain(&things.others).count();
    for offset in (0..20_000).step_by(500) {
        let query = json!({ "query": { "mailbox": { "kind": "everything" }, "offset": offset, "limit": 500 } });
        let page = patiently(device, "threads", query).await?;
        let page = page["items"].as_array().cloned().unwrap_or_default();
        let last = page.len() < 500;
        rows.extend(
            page.into_iter()
                .filter_map(|row| Some((Thing::of(&row)?.name, row))),
        );
        let found = things
            .stars
            .iter()
            .chain(&things.others)
            .filter(|t| rows.contains_key(&t.name))
            .count();
        if last || found == wanted {
            break;
        }
    }
    let inbox = json!(things.inbox);
    for thing in things.stars.iter_mut().chain(&mut things.others) {
        let Some(thread) = rows.get(&thing.name) else {
            continue;
        };
        thing.id = thread["id"].as_i64().unwrap_or(thing.id);
        seen.state.insert(
            ("star", thing.name.clone()),
            (thread["flagged"] == true).to_string(),
        );
        let inside = thread["folderIds"]
            .as_array()
            .is_some_and(|folders| folders.contains(&inbox));
        seen.state.insert(
            ("archive", thing.name.clone()),
            if inside { "inbox" } else { "archived" }.into(),
        );
    }
    let subjects = |list: Value, path: &str| -> Vec<String> {
        let list = list.as_array().cloned().unwrap_or_default();
        list.iter()
            .filter_map(|d| d.pointer(path)?.as_str().map(str::to_owned))
            .collect()
    };
    for subject in subjects(
        patiently(device, "drafts", json!({})).await?,
        "/data/subject",
    ) {
        seen.state.insert(("draft", subject), "there".into());
    }
    for subject in subjects(patiently(device, "outbox", json!({})).await?, "/subject") {
        seen.state.insert(("send", subject), "waiting".into());
    }
    let settings = patiently(device, "settings_get", json!({})).await?;
    seen.state.insert(
        ("setting", "accentHue".into()),
        settings["accentHue"].to_string(),
    );
    Ok(seen)
}

#[derive(Default)]
struct Found {
    lost: Vec<String>,
    /// Of what was confirmed and is gone, how long before the end it was
    /// confirmed (in ms): the window there really is.
    ages: Vec<f64>,
    checked: usize,
}

/// Holds what is there against what was confirmed. `window`: how long before
/// the end something may have been confirmed and still be gone.
fn compare(
    journal: &[Change],
    seen: &HashMap<usize, Seen>,
    sent: &HashMap<String, usize>,
    end: i64,
    window: i64,
    found: &mut Found,
) {
    let mut by_thing: BTreeMap<(usize, &str, &str), Vec<&Change>> = BTreeMap::new();
    for change in journal {
        by_thing
            .entry((change.person, change.what, &change.of))
            .or_default()
            .push(change);
    }
    for ((person, what, of), changes) in by_thing {
        // Whether something cancelled goes out shows in the end.
        let Some(seen) = seen.get(&person).filter(|_| what != "cancel") else {
            continue;
        };
        let mut now = seen
            .state
            .get(&(changes[0].what, of.to_owned()))
            .cloned()
            .unwrap_or("gone".into());
        if what == "send" && sent.contains_key(of) {
            now = "sent".into();
        }
        found.checked += 1;
        let fits = |change: &Change| change.now == now || (what == "send" && now == "waiting");
        // The newest one that shows, and those confirmed after it.
        let shows = changes.iter().rposition(|c| fits(c));
        let gone = &changes[shows.map_or(0, |i| i + 1)..];
        for change in gone {
            let Some(confirmed) = change.confirmed else {
                continue;
            };
            let age = (end - confirmed) as f64 / 1000.0;
            found.ages.push(age);
            if end - confirmed > window {
                found.lost.push(format!("person {person}: {what} {of} → {} was confirmed {age:.0} ms before the end, and is {now}", change.now));
            }
        }
    }
}

pub async fn run(args: &Args) -> Result<(), Failed> {
    let mut args = Args(args.0.clone());
    if !args.0.contains_key("dir") {
        args.0.insert("dir".into(), "target/load/crash".into());
    }
    let rounds = args.number("rounds", 30.0) as usize;
    let window = (args.number("window", 10.0) * 1e6) as i64;
    let _ = std::fs::remove_dir_all(args.dir());
    let mut place = args.place().await?;
    place
        .mail
        .smtp_ms
        .store(args.number("smtp", 150.0) as u64, Relaxed);
    place.start().await?;
    let site = Site::new(args.port());
    let mut dice = Dice::new(&[args.number("seed", micros() as f64) as u64]);

    // The people, once their mail is here and stored.
    let count = args.number("people", 8.0) as usize;
    let mut people = Vec::new();
    for n in 1..=count {
        let mut device = Person::sign_up(&site, n, &format!("p{n}.400@load.test")).await?;
        device
            .add_account(args.port() + IMAP, args.port() + SMTP)
            .await?;
        people.push((device, Things::default()));
    }
    while place.mail.listening().len() < count {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for (device, things) in &mut people {
        let folders = device.call("folders", json!({})).await?;
        let find = |role: &str| {
            folders
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["role"] == role)
                .and_then(|f| f["id"].as_i64())
        };
        things.inbox = find("inbox").ok_or("no inbox")?;
        let page = device.call("threads", inbox(0, 60)).await?;
        let all: Vec<Thing> = page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Thing::of)
            .collect();
        let Some((stars, others)) = all
            .split_at_checked(8)
            .filter(|(_, others)| others.len() > 1)
        else {
            return Err("too few conversations".into());
        };
        (things.stars, things.others) = (stars.to_vec(), others.to_vec());
    }
    // What was synced may take the longer window to be stored.
    println!("{count} people are here; waiting until all of it is stored");
    println!(
        "stopping took {:.0} ms",
        place.stop().await.as_secs_f64() * 1000.0
    );
    place.start().await?;

    let (mut same, mut new) = (Found::default(), Found::default());
    let (mut faults, mut signed_out) = (Vec::new(), 0);
    // What was confirmed: to be sent, with how long before the end if the disk
    // was lost right after; and to be cancelled.
    let mut to_send: Vec<(Change, Option<i64>)> = Vec::new();
    let mut to_cancel: Vec<Change> = Vec::new();
    // When the server was killed, and whether its disk went too.
    let mut ends: Vec<(i64, bool)> = Vec::new();
    let (mut starts, mut opens): (Vec<f64>, [Vec<f64>; 2]) = (Vec::new(), Default::default());
    for round in 1..=rounds {
        let new_disk = round % 2 == 0;
        // Before the changes: what is confirmed later is measured against it.
        let journal: Journal = Arc::default();
        let mut set = JoinSet::new();
        for (device, things) in &people {
            for hand in 0..2 {
                set.spawn(work(
                    device.clone(),
                    things_for(things, hand),
                    journal.clone(),
                    round as u64 * 10 + hand,
                ));
            }
        }
        let run = if dice.chance(0.3) {
            0.1 + dice.unit() * 1.5
        } else {
            2.0 + dice.unit() * args.number("longest", 12.0)
        };
        let until = Instant::now() + Duration::from_secs_f64(run);
        while Instant::now() < until {
            place
                .mail
                .deliver(&people[dice.below(count)].0.person.mail, None);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        place.kill();
        let end = micros();
        set.abort_all();
        while set.join_next().await.is_some() {}
        let journal = std::mem::take(&mut *journal.lock().unwrap());

        // The files as they were left; this also checks what the restore of
        // the round before made.
        faults.extend(check(&place, &people, round)?);
        if new_disk {
            place.new_disk()?;
        }
        let started = place.start().await?;
        starts.push(started.as_secs_f64() * 1000.0);
        ends.push((end, new_disk));
        let looked: Vec<(usize, f64, Result<Seen, String>)> = futures::stream::iter(&mut people)
            .map(|(device, things)| async move {
                let start = Instant::now();
                let _ = patiently(device, "accounts", json!({})).await;
                (
                    device.person.n,
                    start.elapsed().as_secs_f64() * 1000.0,
                    look(device, things).await,
                )
            })
            .buffer_unordered(count)
            .collect()
            .await;
        let mut seen = HashMap::new();
        for (n, ms, result) in looked {
            opens[usize::from(new_disk)].push(ms);
            match result {
                Ok(s) => drop(seen.insert(n, s)),
                Err(why) if why.starts_with("401") => signed_out += 1,
                Err(why) => faults.push(format!("round {round}: person {n} cannot look: {why}")),
            }
        }
        let mut sent: HashMap<String, usize> = HashMap::new();
        for mail in place.mail.sent.lock().unwrap().iter() {
            *sent.entry(mail.subject.clone()).or_default() += 1;
        }
        let found = if new_disk { &mut new } else { &mut same };
        let before = (found.lost.len(), found.ages.len());
        // On the disk nothing may be missing at all.
        compare(
            &journal,
            &seen,
            &sent,
            end,
            if new_disk { window } else { 0 },
            found,
        );
        let confirmed = journal.iter().filter(|c| c.confirmed.is_some()).count();
        println!(
            "round {round:>3}: {} after {run:>4.1} s, {confirmed:>4} changes confirmed, {} gone, {} of them wrongly; up after {:.0} ms",
            if new_disk { "new disk " } else { "same disk" },
            found.ages.len() - before.1,
            found.lost.len() - before.0,
            started.as_secs_f64() * 1000.0,
        );
        for change in journal {
            let Some(at) = change.confirmed else { continue };
            match change.what {
                "send" => to_send.push((
                    change,
                    (new_disk && end - at <= window).then_some((end - at) / 1000),
                )),
                "cancel" => to_cancel.push(change),
                _ => {}
            }
        }
    }

    // Everything that was to be sent goes out in a while, or the person is told
    // that it did not, or that nobody knows: that takes the server a minute
    // and a half.
    let mut told: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..320 {
        let mut waiting = 0;
        told.clear();
        for (device, _) in &people {
            let list = device.call("outbox", json!({})).await.unwrap_or_default();
            for item in list.as_array().into_iter().flatten() {
                let state = item["state"].as_str().unwrap_or_default();
                if matches!(state, "queued" | "sending" | "sent") {
                    waiting += 1;
                } else {
                    let error = item["error"].as_str().unwrap_or_default();
                    told.insert(
                        item["subject"].as_str().unwrap_or_default().into(),
                        format!("{state}: {error}"),
                    );
                }
            }
        }
        if waiting == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let mut sent: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for mail in place.mail.sent.lock().unwrap().iter() {
        sent.entry(mail.subject.clone())
            .or_default()
            .push(mail.at * 1000);
    }
    let missing = |c: &Change| !sent.contains_key(&c.of) && !told.contains_key(&c.of);
    let never: Vec<_> = to_send
        .iter()
        .filter(|(c, late)| late.is_none() && missing(c))
        .collect();
    let late: Vec<i64> = to_send
        .iter()
        .filter(|(c, _)| missing(c))
        .filter_map(|(_, late)| *late)
        .collect();
    // The crash after which something went out: the last one before it. How
    // long before that crash `from` was, and whether the disk was lost.
    let crash = |from: i64, out: i64| {
        let last = ends.iter().rev().find(|(end, _)| *end < out);
        last.filter(|(end, _)| *end > from)
            .map_or((-1, false), |(end, new)| ((end - from) / 1000, *new))
    };
    let mut anyway = [Vec::new(), Vec::new()];
    for change in &to_cancel {
        if let (Some(times), Some(at)) = (sent.get(&change.of), change.confirmed) {
            let (before, new_disk) = crash(at, times[0]);
            anyway[usize::from(new_disk)].push((before, change.of.clone()));
        }
    }
    let mut twice = [Vec::new(), Vec::new()];
    for (subject, times) in &sent {
        for two in times.windows(2) {
            let (before, new_disk) = crash(two[0], two[1]);
            twice[usize::from(new_disk)].push((before, subject.clone()));
        }
    }
    place.stop().await;
    faults.extend(check(&place, &people, rounds + 1)?);

    println!("\n{rounds} crashes, {count} people");
    let middle = |times: &mut Vec<f64>| {
        times.sort_unstable_by(f64::total_cmp);
        let at = |p: f64| {
            times
                .get(((times.len().max(1) - 1) as f64 * p) as usize)
                .copied()
                .unwrap_or(0.0)
        };
        format!("median {:.0} ms, longest {:.0} ms", at(0.5), at(1.0))
    };
    println!("the server was up again: {}", middle(&mut starts));
    println!(
        "a mailbox answered after that: same disk {}; new disk {}",
        middle(&mut opens[0]),
        middle(&mut opens[1])
    );
    for (name, found) in [("same disk", &same), ("new disk", &new)] {
        let oldest = found.ages.iter().copied().fold(0.0, f64::max);
        println!(
            "{name}: {} things checked, {} confirmed changes gone (the oldest was confirmed {oldest:.0} ms before the end), {} of them should not be",
            found.checked,
            found.ages.len(),
            found.lost.len(),
        );
        for what in found.lost.iter().take(12) {
            println!("  LOST {what}");
        }
    }
    println!(
        "mail: {} confirmed to be sent, {} sent, {} where the person was told that it was not or may not have been; {} confirmed and never heard of again",
        to_send.len(),
        sent.len(),
        told.len(),
        never.len(),
    );
    if let (Some(first), Some(last)) = (late.iter().min(), late.iter().max()) {
        println!(
            "  {} more confirmed {first} to {last} ms before the end, and gone with the disk",
            late.len()
        );
    }
    for (subject, why) in told.iter().take(8) {
        println!("  TOLD {subject}: {why}");
    }
    println!("mail cancelled: {}", to_cancel.len());
    for (name, of) in [
        ("cancelled and sent anyway", &mut anyway),
        ("sent twice", &mut twice),
    ] {
        for (disk, of) in ["the same disk", "a new disk"].iter().zip(of) {
            of.sort();
            println!("mail {name} after a crash with {disk}: {}", of.len());
            let (first, last) = (of.iter().take(4), of.iter().skip(4).rev().take(4).rev());
            for (before, subject) in first.chain(last) {
                println!("  {subject}: that was {before} ms before the end");
            }
        }
    }
    for (change, _) in never.iter().take(12) {
        println!("  NEVER {}", change.of);
    }
    println!(
        "databases with faults: {}; people signed out: {signed_out}",
        faults.len()
    );
    for fault in faults.iter().take(12) {
        println!("  FAULT {fault}");
    }
    let bad = same.lost.len()
        + new.lost.len()
        + twice[0].len()
        + twice[1].len()
        + never.len()
        + anyway[0].len()
        + anyway[1].len()
        + faults.len()
        + signed_out;
    if bad > 0 {
        return Err(format!("{bad} things are not as they should be").into());
    }
    println!("nothing is lost");
    Ok(())
}

/// Two hands of a person do not change the same things, so that what comes
/// last is known.
fn things_for(things: &Things, hand: u64) -> Things {
    let half = |all: &[Thing]| all.iter().skip(hand as usize).step_by(2).cloned().collect();
    Things {
        stars: half(&things.stars),
        others: half(&things.others),
        inbox: things.inbox,
    }
}

/// Opens copies of all databases as they are on the disk, and has SQLite and
/// SQLCipher look at every page.
fn check(place: &Place, people: &[(Device, Things)], round: usize) -> Result<Vec<String>, Failed> {
    let wrapped: HashMap<String, String> = place
        .accounts("SELECT id, mailbox_key FROM people")?
        .lines()
        .filter_map(|line| {
            line.split_once('|')
                .map(|(id, key)| (id.into(), key.into()))
        })
        .collect();
    let copies = place.dir.join("copies");
    let mut faults = Vec::new();
    std::fs::create_dir_all(&copies)?;
    for (device, _) in people {
        let user = &device.person.user;
        let from = place.data().join(user).join("data/envelope.db");
        if !from.exists() {
            // Killed before this one was brought back.
            continue;
        }
        let to = copies.join("envelope.db");
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", to.display()));
        }
        std::fs::copy(&from, &to)?;
        let _ = std::fs::copy(
            format!("{}-wal", from.display()),
            format!("{}-wal", to.display()),
        );
        let key = keys::database_key(
            &place.dir.join("key"),
            user,
            wrapped.get(user).ok_or("no key")?,
        )?;
        match keys::open(&to, &key).and_then(|db| keys::faults(&db)) {
            Ok(found) => faults.extend(
                found
                    .into_iter()
                    .map(|f| format!("round {round}: person {}: {f}", device.person.n)),
            ),
            Err(e) => faults.push(format!("round {round}: person {}: {e}", device.person.n)),
        }
    }
    Ok(faults)
}
