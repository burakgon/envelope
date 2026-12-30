//! Calendar synchronization and writes for CalDAV, Google Calendar,
//! Microsoft Graph and local calendars.

mod invitation_locale;
mod moved;
mod scheduling;
#[cfg(test)]
mod scheduling_tests;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::Utc;
use chrono_tz::Tz;
use envelope_ical::{EventStatus, EventTime, PartStat, ScheduleAgent};

pub(crate) use self::moved::Moved;
use self::scheduling::Server;
use super::AccountTokens;
use super::dav::{self, Dav, dav_err};
use crate::calendar::{EditScope, EventInput, placed, to_ms};
use crate::db::calendar::{
    self as cdb, CalendarRow, CalendarSyncState, CalendarUpsert, EventRow, EventWrite,
};
use crate::db::mail::{self, AccountRow};
use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::{AccountKind, EngineEvent};

pub(crate) fn google_err(e: envelope_google::Error) -> Error {
    if e.is_unauthorized() {
        Error::Auth(e.to_string())
    } else {
        Error::Other(e.to_string())
    }
}

pub(crate) fn graph_err(e: envelope_graph::GraphError) -> Error {
    if e.is_transient() {
        Error::Network(e.to_string())
    } else {
        Error::Other(e.to_string())
    }
}

pub(crate) fn google_client(
    engine: &Engine,
    account_id: i64,
) -> Result<envelope_google::GoogleClient> {
    #[cfg(test)]
    if let Some(root) = engine.api_base.lock().clone() {
        return envelope_google::GoogleClient::with_config(
            std::sync::Arc::new(envelope_google::StaticToken::new("token")),
            envelope_google::ClientConfig::with_api_root(&root),
        )
        .map_err(google_err);
    }
    envelope_google::GoogleClient::new(AccountTokens::new(engine, account_id)).map_err(google_err)
}

pub(crate) fn graph_client(
    engine: &Engine,
    account_id: i64,
) -> Result<envelope_graph::GraphClient> {
    let account = engine.account_row(account_id)?;
    open_mailbox(engine, account.signs_in_with(), account.shared_address())
}

/// A client for a mailbox at Microsoft: the one of the account that signs in,
/// or one at another `address` that is shared with it.
pub(crate) fn open_mailbox(
    engine: &Engine,
    account_id: i64,
    address: Option<String>,
) -> Result<envelope_graph::GraphClient> {
    #[cfg(test)]
    if let Some(base) = engine.api_base.lock().clone() {
        return envelope_graph::GraphClient::builder(std::sync::Arc::new(
            envelope_graph::StaticToken::new("token"),
        ))
        .base_url(base)
        .mailbox(address)
        .retry_policy(envelope_graph::RetryPolicy::none())
        .time_zone_resolver(envelope_ical::resolve_tzid)
        .build()
        .map_err(graph_err);
    }
    envelope_graph::GraphClient::builder(AccountTokens::new(engine, account_id))
        .mailbox(address)
        .time_zone_resolver(envelope_ical::resolve_tzid)
        .build()
        .map_err(graph_err)
}

async fn dav_client(engine: &Engine, account: &AccountRow) -> Result<envelope_dav::DavClient> {
    let url = account
        .config
        .caldav_url
        .clone()
        .ok_or_else(|| Error::Invalid("no CalDAV server configured".into()))?;
    dav::client(engine, account, &url).await
}

/// Synchronizes all calendars of an account.
pub(crate) async fn sync_account(engine: &Engine, account: &AccountRow) -> Result<()> {
    match account.kind {
        AccountKind::Gmail if account.has_everything() => google_sync(engine, account).await,
        AccountKind::Microsoft if account.has_everything() => graph_sync(engine, account).await,
        AccountKind::Microsoft => Ok(()),
        AccountKind::Exchange => super::ews::calendar::sync_account(engine, account).await,
        AccountKind::Imap | AccountKind::Gmail if account.config.caldav_url.is_some() => {
            caldav_sync(engine, account).await
        }
        AccountKind::Imap | AccountKind::Gmail => Ok(()),
    }
}

/// Background loop keeping calendars fresh and firing reminders.
pub(crate) fn spawn_scheduler(engine: Engine) {
    if engine.hosted {
        return spawn_hosted(&engine);
    }
    engine.clone().spawn(async move {
        let mut next_sync = std::time::Instant::now();
        loop {
            if std::time::Instant::now() >= next_sync {
                sync_all(&engine).await;
                next_sync = std::time::Instant::now() + SYNC_INTERVAL;
            }
            if let Err(e) = engine.check_reminders(now_ms()) {
                tracing::debug!("reminders: {e}");
            }
            tokio::select! {
                _ = engine.shutdown.cancelled() => return,
                _ = engine.calendar_wake.notified() => { next_sync = std::time::Instant::now(); }
                _ = tokio::time::sleep(Duration::from_secs(30)) => {}
            }
        }
    });
}

/// How often calendars are checked for changes on the server.
const SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Synchronizes the calendars of all accounts. Returns whether there are any.
async fn sync_all(engine: &Engine) -> bool {
    let accounts = engine.db.read(mail::list_accounts).unwrap_or_default();
    tracing::debug!("calendar sync for {} accounts", accounts.len());
    let mut any = false;
    for a in accounts.into_iter().filter(|a| a.enabled) {
        any = true;
        if dav::is_left_alone(&a, Dav::Calendars) {
            continue;
        }
        let round = crate::heavy::guarded(sync_account(engine, &a)).await;
        dav::note(engine, &a, Dav::Calendars, &round);
        if let Err(e) = round {
            tracing::warn!(account = a.id, "calendar sync failed: {e}");
        }
    }
    any
}

/// The same on a server, where hundreds of engines run: nothing ticks. One
/// loop syncs, and rests while there are no accounts; the other sleeps until
/// the next reminder is due, or calendars change.
fn spawn_hosted(engine: &Engine) {
    let this = engine.clone();
    engine.spawn(async move {
        loop {
            let wait = if this.round(Box::pin(sync_all(&this))).await {
                SYNC_INTERVAL
            } else {
                super::RESTING
            };
            tokio::select! {
                _ = this.shutdown.cancelled() => return,
                _ = this.calendar_wake.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
    let this = engine.clone();
    engine.spawn(async move {
        loop {
            let look = this.clone();
            let next = tokio::task::spawn_blocking(move || look.hosted_reminders(now_ms())).await;
            let wait = match next {
                Ok(Ok(next)) => next.map_or(super::LONGEST, super::until),
                Ok(Err(e)) => {
                    tracing::debug!("reminders: {e}");
                    Duration::from_secs(30)
                }
                Err(e) => {
                    tracing::warn!("reminders: {e}");
                    Duration::from_secs(30)
                }
            };
            tokio::select! {
                _ = this.shutdown.cancelled() => return,
                _ = this.reminders_wake.notified() => this.settle(super::SETTLE).await,
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
}

// ---------------------------------------------------------------------------
// CalDAV

async fn caldav_sync(engine: &Engine, account: &AccountRow) -> Result<()> {
    let client = dav_client(engine, account).await?;
    let url = account.config.caldav_url.as_deref().unwrap_or_default();
    let home = dav::home(engine, account, &client, Dav::Calendars, url).await?;
    let remote = client.list_calendars(&home).await.map_err(dav_err)?;
    let remote: Vec<_> = remote.into_iter().filter(|c| c.components.vevent).collect();
    let upserts: Vec<CalendarUpsert> = remote
        .iter()
        .enumerate()
        .map(|(i, c)| CalendarUpsert {
            remote_id: c.href.clone(),
            name: c
                .display_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "Calendar".into()),
            color: c.color.clone().unwrap_or_else(|| account.color.clone()),
            read_only: c.read_only,
            is_default: i == 0,
            timezone: None,
            sort_order: c.order.map(i64::from).unwrap_or(i as i64),
            visible_default: true,
        })
        .collect();
    let account_id = account.id;
    engine.db.write(|tx| {
        dav::is_as_before(tx, account)?;
        cdb::sync_calendars(tx, account_id, "caldav", &upserts).map(|_| ())
    })?;
    let rows = engine.db.read(|c| cdb::account_calendars(c, account_id))?;
    let mut changed = Vec::new();
    for dav in &remote {
        let Some(row) = rows.iter().find(|r| r.remote_id == dav.href) else {
            continue;
        };
        match caldav_sync_calendar(engine, &client, row, dav).await {
            Ok(true) => changed.push(row.id),
            Ok(false) => {}
            Err(e) => tracing::warn!("calendar {} sync failed: {e}", row.id),
        }
    }
    if !changed.is_empty() {
        engine.emit(EngineEvent::CalendarChanged {
            calendar_ids: changed,
        });
    }
    Ok(())
}

async fn caldav_sync_calendar(
    engine: &Engine,
    client: &envelope_dav::DavClient,
    row: &CalendarRow,
    dav: &envelope_dav::Calendar,
) -> Result<bool> {
    let state = &row.sync_state;
    if state.last_sync.is_some() && dav.ctag.is_some() && state.ctag == dav.ctag {
        return Ok(false);
    }
    let local: HashMap<String, Option<String>> = engine
        .db
        .read(|c| cdb::remote_etags(c, row.id))?
        .into_iter()
        .collect();
    let mut sync_token = None;
    let (changed, removed): (Vec<String>, Vec<String>) = {
        let delta = if dav.supports_sync {
            match client
                .sync_collection(&row.remote_id, state.sync_token.as_deref())
                .await
            {
                Ok(d) => Some(d),
                Err(e) if e.requires_full_resync() => None,
                Err(e) => return Err(dav_err(e)),
            }
        } else {
            None
        };
        match delta {
            Some(d) => {
                sync_token = d.sync_token.clone();
                let changed = d
                    .changed
                    .into_iter()
                    .filter(|o| {
                        local
                            .get(&o.href)
                            .is_none_or(|etag| etag.is_none() || *etag != o.etag)
                    })
                    .map(|o| o.href)
                    .collect();
                (changed, d.removed)
            }
            None => {
                let server = client.list_etags(&row.remote_id).await.map_err(dav_err)?;
                let server_map: HashMap<&str, &Option<String>> =
                    server.iter().map(|o| (o.href.as_str(), &o.etag)).collect();
                let changed = server
                    .iter()
                    .filter(|o| {
                        local
                            .get(&o.href)
                            .is_none_or(|etag| etag.is_none() || *etag != o.etag)
                    })
                    .map(|o| o.href.clone())
                    .collect();
                let removed = local
                    .keys()
                    .filter(|h| !server_map.contains_key(h.as_str()))
                    .cloned()
                    .collect();
                (changed, removed)
            }
        }
    };
    let any = !changed.is_empty() || !removed.is_empty();
    // Stored a part at a time: a server can answer with more than fits into
    // memory.
    for chunk in changed.chunks(MULTIGET_CHUNK) {
        let result = client
            .multiget(&row.remote_id, chunk)
            .await
            .map_err(dav_err)?;
        for obj in result.objects {
            store_ics(engine, row.id, &obj.href, obj.etag.as_deref(), &obj.data)?;
        }
        for gone in result.missing {
            engine
                .db
                .write(|tx| cdb::delete_by_remote(tx, row.id, &gone).map(|_| ()))?;
        }
    }
    for href in &removed {
        engine
            .db
            .write(|tx| cdb::delete_by_remote(tx, row.id, href).map(|_| ()))?;
    }
    let new_state = CalendarSyncState {
        ctag: dav.ctag.clone(),
        sync_token: sync_token.or_else(|| dav.sync_token.clone()),
        cursor: None,
        last_sync: Some(now_ms()),
    };
    if any
        || new_state.ctag != state.ctag
        || new_state.sync_token != state.sync_token
        || !super::noted(state.last_sync)
    {
        engine
            .db
            .write(|tx| cdb::set_calendar_sync_state(tx, row.id, &new_state))?;
    }
    Ok(any)
}

/// Objects fetched per `calendar-multiget`.
const MULTIGET_CHUNK: usize = 100;

/// How much the rows of one CalDAV resource take. Each keeps all of it, and
/// there is one event in it, with its changed occurrences.
const MAX_RESOURCE: usize = 64 << 20;

/// Replaces the rows of one CalDAV resource with the events it contains.
pub(crate) fn store_ics(
    engine: &Engine,
    calendar_id: i64,
    href: &str,
    etag: Option<&str>,
    data: &str,
) -> Result<()> {
    let parse = || envelope_ical::parse_calendar(data);
    let parsed = match crate::heavy::reading(data.len(), parse) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("unparseable object in calendar {calendar_id}: {e}");
            return Ok(());
        }
    };
    let most = (MAX_RESOURCE / data.len().max(1)).max(1);
    let mut kept = HashSet::new();
    for event in parsed.events.iter().take(most) {
        kept.insert(engine.store_event(
            calendar_id,
            event,
            Some(href),
            etag,
            Some(data),
            None,
            false,
        )?);
    }
    engine
        .db
        .write(|tx| cdb::keep_events(tx, calendar_id, Some(href), &kept))
}

// ---------------------------------------------------------------------------
// Google Calendar

async fn google_sync(engine: &Engine, account: &AccountRow) -> Result<()> {
    let client = google_client(engine, account.id)?;
    let cals = client.list_calendars().await.map_err(google_err)?;
    let upserts: Vec<CalendarUpsert> = cals
        .iter()
        .filter(|c| !c.deleted)
        .enumerate()
        .map(|(i, c)| CalendarUpsert {
            remote_id: c.id.clone(),
            name: c.display_name().to_string(),
            color: c
                .background_color
                .clone()
                .unwrap_or_else(|| account.color.clone()),
            read_only: c.read_only,
            is_default: c.primary,
            timezone: c.time_zone.clone(),
            sort_order: if c.primary { 0 } else { i as i64 + 1 },
            visible_default: c.selected && !c.hidden,
        })
        .collect();
    let account_id = account.id;
    engine
        .db
        .write(|tx| cdb::sync_calendars(tx, account_id, "google", &upserts).map(|_| ()))?;
    let rows = engine.db.read(|c| cdb::account_calendars(c, account_id))?;
    let mut changed = Vec::new();
    for row in rows {
        match google_sync_calendar(engine, &client, &row).await {
            Ok(true) => changed.push(row.id),
            Ok(false) => {}
            Err(e) => tracing::warn!("google calendar {} sync failed: {e}", row.id),
        }
    }
    if !changed.is_empty() {
        engine.emit(EngineEvent::CalendarChanged {
            calendar_ids: changed,
        });
        follow_task_times(engine, account_id).await?;
    }
    Ok(())
}

/// Some of the events may be the times of tasks.
async fn follow_task_times(engine: &Engine, account_id: i64) -> Result<()> {
    use crate::db::{blocks, tasks as tdb};
    let list_ids = super::tasks::google::follow_blocks(engine, account_id).await?;
    if !list_ids.is_empty() {
        engine.emit(EngineEvent::TasksChanged { list_ids });
    }
    // A new task: its time is here first.
    let is_new = engine.db.read(|c| {
        Ok(!tdb::account_lists(c, account_id)?.is_empty()
            && blocks::any_without_task(c, account_id)?)
    })?;
    if is_new {
        super::tasks::wake(engine);
    }
    Ok(())
}

/// Stores an event as Google has it now.
pub(crate) fn store_google_event(
    engine: &Engine,
    tx: &rusqlite::Transaction<'_>,
    calendar_id: i64,
    event: &envelope_google::GoogleEvent,
) -> Result<i64> {
    let mut data = serde_json::json!({ "id": event.id, "recurringEventId": event.recurring_event_id, "htmlLink": event.html_link });
    if let Some(task) = event.task() {
        data[cdb::TASK] = task.into();
    }
    let (start_ts, end_ts, until_ts) = placed(&event.event, engine.time_zone());
    cdb::upsert_event(
        tx,
        &EventWrite {
            calendar_id,
            remote_id: Some(&event.id),
            etag: event.etag.as_deref(),
            event: &event.event,
            raw: None,
            provider_data: Some(&data),
            start_ts,
            end_ts,
            until_ts,
            expanded: false,
        },
    )
}

async fn google_sync_calendar(
    engine: &Engine,
    client: &envelope_google::GoogleClient,
    row: &CalendarRow,
) -> Result<bool> {
    use envelope_google::EventSyncOptions;
    let mut full = row.sync_state.cursor.is_none();
    let mut any = false;
    loop {
        let opts = match (&row.sync_state.cursor, full) {
            (Some(token), false) => EventSyncOptions::incremental(token.clone()),
            _ => EventSyncOptions::full().time_min(Utc::now() - chrono::Duration::days(365)),
        };
        let mut kept = HashSet::new();
        let mut sync = client.event_sync(row.remote_id.clone(), opts);
        let mut token = None;
        let mut expired = false;
        loop {
            match sync.next_page().await {
                Ok(Some(page)) => {
                    any |= !page.events.is_empty()
                        || !page.deleted_event_ids.is_empty()
                        || !page.cancelled_occurrences.is_empty();
                    for ge in &page.events {
                        kept.insert(
                            engine
                                .db
                                .write(|tx| store_google_event(engine, tx, row.id, ge))?,
                        );
                    }
                    for co in &page.cancelled_occurrences {
                        let master = engine
                            .db
                            .read(|c| cdb::rows_by_remote(c, row.id, &co.recurring_event_id))?;
                        if let Some(m) = master.into_iter().find(|r| r.is_recurring) {
                            let mut e = envelope_ical::Event::new(
                                m.uid.clone(),
                                co.original_start.clone(),
                                co.original_start.clone(),
                            );
                            e.recurrence_id = Some(co.original_start.clone());
                            e.status = EventStatus::Cancelled;
                            kept.insert(engine.store_event(
                                row.id,
                                &e,
                                Some(&co.id),
                                None,
                                None,
                                None,
                                false,
                            )?);
                        }
                    }
                    for id in &page.deleted_event_ids {
                        engine
                            .db
                            .write(|tx| cdb::delete_by_remote(tx, row.id, id).map(|_| ()))?;
                    }
                    if page.next_sync_token.is_some() {
                        token = page.next_sync_token.clone();
                    }
                }
                Ok(None) => break,
                Err(envelope_google::Error::SyncTokenExpired) => {
                    expired = true;
                    break;
                }
                Err(e) => return Err(google_err(e)),
            }
        }
        if expired && !full {
            full = true;
            continue;
        }
        if full && !expired {
            engine
                .db
                .write(|tx| cdb::keep_events(tx, row.id, None, &kept))?;
        }
        let state = CalendarSyncState {
            cursor: token,
            last_sync: Some(now_ms()),
            ..Default::default()
        };
        if any || full || !super::noted(row.sync_state.last_sync) {
            engine
                .db
                .write(|tx| cdb::set_calendar_sync_state(tx, row.id, &state))?;
        }
        return Ok(any);
    }
}

// ---------------------------------------------------------------------------
// Microsoft Graph

fn graph_window() -> Result<envelope_graph::TimeWindow> {
    envelope_graph::TimeWindow::new(
        Utc::now() - chrono::Duration::days(180),
        Utc::now() + chrono::Duration::days(400),
    )
    .map_err(graph_err)
}

async fn graph_sync(engine: &Engine, account: &AccountRow) -> Result<()> {
    let client = graph_client(engine, account.id)?;
    let cals = client.list_calendars().await.map_err(graph_err)?;
    let upserts: Vec<CalendarUpsert> = cals
        .iter()
        .enumerate()
        .map(|(i, c)| CalendarUpsert {
            remote_id: c.id.clone(),
            name: c.name.clone(),
            color: c.css_color().unwrap_or_else(|| account.color.clone()),
            read_only: !c.can_edit,
            is_default: c.is_default_calendar,
            timezone: None,
            sort_order: if c.is_default_calendar {
                0
            } else {
                i as i64 + 1
            },
            visible_default: true,
        })
        .collect();
    let account_id = account.id;
    engine
        .db
        .write(|tx| cdb::sync_calendars(tx, account_id, "graph", &upserts).map(|_| ()))?;
    let rows = engine.db.read(|c| cdb::account_calendars(c, account_id))?;
    let mut changed = Vec::new();
    for row in rows {
        match graph_sync_calendar(engine, &client, &row).await {
            Ok(true) => changed.push(row.id),
            Ok(false) => {}
            Err(e) => tracing::warn!("graph calendar {} sync failed: {e}", row.id),
        }
    }
    if !changed.is_empty() {
        engine.emit(EngineEvent::CalendarChanged {
            calendar_ids: changed,
        });
    }
    Ok(())
}

/// Reads a calendar again, all of it: Microsoft lists occurrences for a window of time only.
/// Returns whether anything is different from before.
async fn graph_sync_calendar(
    engine: &Engine,
    client: &envelope_graph::GraphClient,
    row: &CalendarRow,
) -> Result<bool> {
    let window = graph_window()?;
    let events = client
        .calendar_view(Some(&row.remote_id), &window)
        .await
        .map_err(graph_err)?;
    let (this, calendar_id) = (engine.clone(), row.id);
    let noted = super::noted(row.sync_state.last_sync);
    engine
        .db
        .write_async(move |tx| {
            let before = tx.total_changes();
            let mut kept = HashSet::new();
            for ge in &events {
                let pd = serde_json::json!({ "id": ge.id, "seriesMasterId": ge.series_master_id, "isOrganizer": ge.is_organizer, "allowNewTimeProposals": ge.allow_new_time_proposals });
                let (start_ts, end_ts, until_ts) = placed(&ge.event, this.time_zone());
                kept.insert(cdb::upsert_event(
                    tx,
                    &EventWrite {
                        calendar_id,
                        remote_id: Some(&ge.id),
                        etag: ge.change_key.as_deref(),
                        event: &ge.event,
                        raw: None,
                        provider_data: Some(&pd),
                        start_ts,
                        end_ts,
                        until_ts,
                        expanded: true,
                    },
                )?);
            }
            cdb::keep_events(tx, calendar_id, None, &kept)?;
            let any = tx.total_changes() != before;
            if any || !noted {
                let state = CalendarSyncState {
                    last_sync: Some(now_ms()),
                    ..Default::default()
                };
                cdb::set_calendar_sync_state(tx, calendar_id, &state)?;
            }
            Ok(any)
        })
        .await
}

// ---------------------------------------------------------------------------
// Writes

fn provider_id(row: &EventRow) -> Option<String> {
    row.provider_data
        .as_ref()
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| row.remote_id.clone())
}

fn account_of(engine: &Engine, cal: &CalendarRow) -> Result<AccountRow> {
    let id = cal
        .account_id
        .ok_or_else(|| Error::Invalid("local calendar".into()))?;
    engine.account_row(id)
}

/// Creates an event on the server (or locally) and stores it.
pub(crate) async fn write_create(
    engine: &Engine,
    cal: &CalendarRow,
    event: &envelope_ical::Event,
    conference: bool,
) -> Result<i64> {
    match cal.kind.as_str() {
        "local" | "subscription" => {
            engine.store_event(cal.id, event, None, None, None, None, false)
        }
        "caldav" => {
            let account = account_of(engine, cal)?;
            let client = dav_client(engine, &account).await?;
            let ics =
                envelope_ical::create_calendar(event).map_err(|e| Error::Other(e.to_string()))?;
            let href = envelope_dav::object_href(
                &cal.remote_id,
                &event.uid,
                envelope_dav::ObjectKind::Calendar,
            )
            .map_err(dav_err)?;
            // Someone else's meeting filed here (an invitation answered) is
            // not sent out again.
            let organizes = event
                .organizer
                .as_ref()
                .is_none_or(|o| o.email.eq_ignore_ascii_case(&account.email));
            let guests = !event.attendees.is_empty();
            let server = Server::ask(&client, &cal.remote_id, &account.email, guests).await;
            let stored = server
                .store(
                    &href,
                    &event.uid,
                    ics,
                    envelope_dav::Precondition::IfNoneMatch,
                    organizes,
                    None,
                )
                .await?;
            if organizes {
                tell(
                    engine,
                    &account,
                    &server,
                    &stored.said,
                    event,
                    Notice::Invited,
                )
                .await?;
            }
            let etag = stored.etag.as_deref();
            if server.automatic {
                store_ics(engine, cal.id, &href, etag, &stored.ics)?;
                let rows = engine.db.read(|c| cdb::rows_by_remote(c, cal.id, &href))?;
                if let Some(row) = rows.first() {
                    return Ok(row.id);
                }
            }
            engine.store_event(
                cal.id,
                event,
                Some(&href),
                etag,
                Some(&stored.ics),
                None,
                false,
            )
        }
        "google" => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let opts = envelope_google::WriteOptions {
                add_google_meet: conference,
                ..google_tells(!event.attendees.is_empty())
            };
            let ge = client
                .insert_event(
                    &cal.remote_id,
                    &envelope_google::GoogleEvent::new(event.clone()),
                    &opts,
                )
                .await
                .map_err(google_err)?;
            engine
                .db
                .write(|tx| store_google_event(engine, tx, cal.id, &ge))
        }
        "graph" => {
            let account = account_of(engine, cal)?;
            let client = graph_client(engine, account.id)?;
            let opts = envelope_graph::EventWriteOptions {
                online_meeting: conference
                    .then_some(envelope_graph::OnlineMeetingProvider::TeamsForBusiness),
                ..Default::default()
            };
            let ge = client
                .create_event(Some(&cal.remote_id), event, &opts)
                .await
                .map_err(graph_err)?;
            if event.is_recurring() {
                // Graph calendars store expanded instances; fetch them. The
                // first of them stands for the series.
                graph_sync_calendar(engine, &client, cal).await?;
                let first = engine
                    .db
                    .read(|c| cdb::first_of_series(c, cal.id, &ge.id))?;
                return Ok(first.unwrap_or(0));
            }
            let pd = serde_json::json!({ "id": ge.id, "seriesMasterId": ge.series_master_id, "isOrganizer": ge.is_organizer, "allowNewTimeProposals": ge.allow_new_time_proposals });
            engine.store_event(
                cal.id,
                &ge.event,
                Some(&ge.id),
                ge.change_key.as_deref(),
                None,
                Some(&pd),
                true,
            )
        }
        "ews" => super::ews::calendar::write_create(engine, cal, event).await,
        other => Err(Error::Invalid(format!("unsupported calendar type {other}"))),
    }
}

/// UNTIL value that ends a series just before `rid`.
fn until_before(rid: &EventTime, tz: Tz) -> String {
    match rid {
        EventTime::Date { date } => date
            .pred_opt()
            .unwrap_or(*date)
            .format("%Y%m%d")
            .to_string(),
        other => {
            let ms = to_ms(other, tz) - 1000;
            chrono::DateTime::from_timestamp_millis(ms)
                .unwrap_or_else(Utc::now)
                .format("%Y%m%dT%H%M%SZ")
                .to_string()
        }
    }
}

fn rrule_with_until(rrule: &str, until: &str) -> String {
    let parts: Vec<&str> = rrule
        .split(';')
        .filter(|p| {
            !p.to_ascii_uppercase().starts_with("UNTIL=")
                && !p.to_ascii_uppercase().starts_with("COUNT=")
        })
        .collect();
    format!("{};UNTIL={until}", parts.join(";"))
}

/// The rule of the series that goes on from the occurrence `rid`: the one the
/// person `chose`, or that of the old `series`. A number of times (`COUNT`)
/// then counts without those that stay with the old one.
pub(crate) fn rule_from(
    series: &envelope_ical::Event,
    rid: &EventTime,
    chosen: Option<&str>,
    tz: Tz,
) -> Option<String> {
    let old = series.rrule.as_deref();
    let Some(rule) = old.filter(|old| chosen.is_none_or(|chosen| chosen == *old)) else {
        return chosen.map(str::to_owned);
    };
    let is_count = |part: &&str| part.to_ascii_uppercase().starts_with("COUNT=");
    let Some(count) = rule
        .split(';')
        .find(is_count)
        .and_then(|part| part[6..].trim().parse::<usize>().ok())
    else {
        return Some(rule.to_owned());
    };
    // COUNT includes the days that were taken out, and no extra ones.
    let mut plain = series.clone();
    plain.exdates.clear();
    plain.rdates.clear();
    let ctx = envelope_ical::TzContext::new();
    let options = envelope_ical::ExpandOptions::with_default_tz(tz);
    let start = ctx.to_utc(&series.start, tz);
    let end = ctx.to_utc(rid, tz);
    let before = envelope_ical::expand(&plain, &[], start, end, &ctx, &options)
        .occurrences
        .into_iter()
        .filter(|o| o.start < end)
        .count();
    let parts = rule.split(';').map(|part| match is_count(&part) {
        true => format!("COUNT={}", count.saturating_sub(before).max(1)),
        false => part.to_owned(),
    });
    Some(parts.collect::<Vec<_>>().join(";"))
}

/// What a change of `scope` means for the event `row`, opened at `rid`: this and
/// the following ones from the first day on are all of them.
fn scope_of(row: &EventRow, rid: Option<&EventTime>, scope: EditScope, tz: Tz) -> EditScope {
    let Some(rid) = rid.filter(|_| row.is_recurring) else {
        return EditScope::All;
    };
    let first = to_ms(rid, tz) <= to_ms(&row.event.start, tz);
    match scope {
        EditScope::Following if first => EditScope::All,
        scope => scope,
    }
}

pub(crate) async fn write_update(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    rid: Option<EventTime>,
    scope: EditScope,
    input: &EventInput,
) -> Result<()> {
    if cal.kind == "ews" {
        return super::ews::calendar::write_update(engine, cal, row, scope, input).await;
    }
    if cal.kind == "graph"
        && let Some(master_id) = graph_series_master(row)
    {
        return graph_write_occurrence(engine, cal, row, &master_id, scope, input).await;
    }
    let scope = scope_of(row, rid.as_ref(), scope, engine.time_zone());

    match scope {
        EditScope::Following => {
            let rid = rid.expect("series edits have a recurrence id");
            // A new series from this occurrence on, and then the old one ends before it: if one
            // of the two fails, there is an event too many rather than none.
            let mut event = rest_of_series(engine, cal, row, &rid, input)?;
            event.attendees = row.event.attendees.clone();
            event.organizer = row.event.organizer.clone();
            write_create(engine, cal, &event, false).await?;
            let mut master = row.event.clone();
            if let Some(rule) = &master.rrule {
                master.rrule = Some(rrule_with_until(
                    rule,
                    &until_before(&rid, engine.time_zone()),
                ));
            }
            replace_master(engine, cal, row, &master).await
        }
        EditScope::This => {
            let rid = rid.expect("series edits have a recurrence id");
            let tz = engine.time_zone();
            let existing = engine
                .db
                .read(|c| cdb::series_rows(c, row.calendar_id, &row.uid))?
                .into_iter()
                .find(|r| r.recurrence_id.as_ref().map(|t| to_ms(t, tz)) == Some(to_ms(&rid, tz)));
            let mut base = match &existing {
                Some(o) => o.event.clone(),
                None => {
                    let mut e = row.event.clone();
                    e.rrule = None;
                    e.rdates.clear();
                    e.exdates.clear();
                    e
                }
            };
            base.recurrence_id = Some(rid.clone());
            let mut single = input.clone();
            single.rrule = None;
            let mut event = engine.event_from_input(&single, Some(&base), cal)?;
            event.recurrence_id = Some(rid.clone());
            event.uid = row.uid.clone();
            write_override(engine, cal, row, existing.as_ref(), &event).await
        }
        _ => {
            let event = whole_series(engine, cal, row, rid.as_ref(), input)?;
            replace_master(engine, cal, row, &event).await
        }
    }
}

/// The series that goes on from the occurrence `rid`, as a form changes it.
pub(crate) fn rest_of_series(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    rid: &EventTime,
    input: &EventInput,
) -> Result<envelope_ical::Event> {
    let tz = engine.time_zone();
    let mut fresh = input.clone();
    fresh.rrule = rule_from(&row.event, rid, input.rrule.as_deref(), tz);
    let mut event = engine.event_from_input(&fresh, None, cal)?;
    let known = known_occurrence(engine, row, rid)?;
    go_on(&row.event, rid, &known, &mut event, tz);
    Ok(event)
}

/// Lets `event`, which a form made of the occurrence `known` of `series` on
/// `rid`, go on with that series: when the occurrence was put on another day,
/// the others after it go along. Days that were taken out stay out.
pub(crate) fn go_on(
    series: &envelope_ical::Event,
    rid: &EventTime,
    known: &envelope_ical::Event,
    event: &mut envelope_ical::Event,
    tz: Tz,
) {
    let tz = zone_of(&event.start).unwrap_or(tz);
    let old = zone_of(&series.start).unwrap_or(tz);
    let (from, was) = (wall(rid, old).date(), wall(&known.start, old));
    let (form, is) = (event.start.clone(), wall(&event.start, tz));
    let length = wall(&event.end, tz) - is;
    let at = |day: chrono::NaiveDate| in_form(&form, day.and_time(was.time()));
    let mut rest = series.clone();
    rest.start = at(from);
    rest.rrule = rule_from(series, rid, None, tz);
    let taken_out = series.exdates.iter().map(|day| wall(day, old).date());
    event.exdates = taken_out.filter(|day| *day > from).map(at).collect();
    let moved = Moved::new(from, was, is);
    let times = (event.start.clone(), event.end.clone());
    moved.series(&rest, event, length, tz);
    if !moved.to_another_day() {
        (event.start, event.end) = times;
    }
}

/// An event as a form changes it. One of a series may have been opened at its
/// occurrence `rid` and saved for all of them: the form has the times of that
/// occurrence, so the series keeps its beginning and moves only as far as the
/// occurrence was moved. Without `rid` the form has those of the series itself.
pub(crate) fn whole_series(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    rid: Option<&EventTime>,
    input: &EventInput,
) -> Result<envelope_ical::Event> {
    let mut event = engine.event_from_input(input, Some(&row.event), cal)?;
    event.uid = row.uid.clone();
    if row.is_recurring && input.rrule.is_none() {
        // Keep the recurrence when the form did not touch it.
        event.rrule = row.event.rrule.clone();
    }
    if !row.is_recurring {
        return Ok(event);
    }
    let known = match rid {
        Some(rid) => known_occurrence(engine, row, rid)?,
        None => row.event.clone(),
    };
    // Each on its own clocks: put into another zone, a series stays at ten in the morning.
    let tz = zone_of(&event.start).unwrap_or_else(|| engine.time_zone());
    let old = zone_of(&row.event.start).unwrap_or(tz);
    let long = |e: &envelope_ical::Event| {
        let tz = zone_of(&e.start).unwrap_or(tz);
        wall(&e.end, tz) - wall(&e.start, tz)
    };
    let (was, is) = (wall(&known.start, old), wall(&event.start, tz));
    let length = if long(&event) == long(&known) {
        long(&row.event)
    } else {
        long(&event)
    };
    let asked = input.timezone.as_deref();
    if was == is
        && length == long(&row.event)
        && event.is_all_day() == row.event.is_all_day()
        && (event.is_all_day()
            || asked
                .is_none_or(|zone| envelope_ical::resolve_tzid(zone) == zone_of(&row.event.start)))
    {
        event.start = row.event.start.clone();
        event.end = row.event.end.clone();
        return Ok(event);
    }
    let from = wall(rid.unwrap_or(&row.event.start), old).date();
    Moved::new(from, was, is).series(&row.event, &mut event, length, old);
    Ok(event)
}

/// The zone in which an event is planned.
pub(crate) fn zone_of(time: &EventTime) -> Option<Tz> {
    match time {
        EventTime::Zoned { tzid, .. } => envelope_ical::resolve_tzid(tzid),
        // Its days and its rule are those of this zone, wherever we are.
        EventTime::Utc { .. } => Some(Tz::UTC),
        _ => None,
    }
}

/// What the clocks of `tz` show at `time`; of a day, its midnight.
pub(crate) fn wall(time: &EventTime, tz: Tz) -> chrono::NaiveDateTime {
    match time {
        EventTime::Date { date } => date.and_time(chrono::NaiveTime::MIN),
        EventTime::Floating { local } => *local,
        time => envelope_ical::TzContext::new()
            .to_utc(time, tz)
            .with_timezone(&tz)
            .naive_local(),
    }
}

/// `wall` as a time of the same kind as `form`: a day, or in the same zone.
fn in_form(form: &EventTime, wall: chrono::NaiveDateTime) -> EventTime {
    match form {
        EventTime::Date { .. } => EventTime::Date { date: wall.date() },
        EventTime::Zoned { tzid, .. } => EventTime::Zoned {
            local: wall,
            tzid: tzid.clone(),
        },
        EventTime::Utc { .. } => EventTime::Utc { at: wall.and_utc() },
        EventTime::Floating { .. } => EventTime::Floating { local: wall },
    }
}

/// The series an event of a Microsoft 365 calendar is an occurrence of.
fn graph_series_master(row: &EventRow) -> Option<String> {
    row.provider_data
        .as_ref()
        .and_then(|p| p.get("seriesMasterId"))
        .and_then(|v| v.as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

/// `time` moved by `ms` milliseconds (whole days for a date), in the same form.
fn moved_by(time: &EventTime, ms: i64) -> EventTime {
    let delta = chrono::TimeDelta::milliseconds(ms);
    match time {
        EventTime::Date { date } => EventTime::Date {
            date: *date + chrono::TimeDelta::days(ms.div_euclid(86_400_000)),
        },
        EventTime::Zoned { local, tzid } => EventTime::Zoned {
            local: *local + delta,
            tzid: tzid.clone(),
        },
        EventTime::Utc { at } => EventTime::Utc { at: *at + delta },
        EventTime::Floating { local } => EventTime::Floating {
            local: *local + delta,
        },
    }
}

/// Changes an occurrence of a Microsoft 365 series. Microsoft 365 keeps each
/// occurrence as an event of its own, without the series' rule: one
/// occurrence changes by its own id (Microsoft 365 makes it an exception);
/// the whole series changes through its master, moving as far as this
/// occurrence moved; "this and following" ends the series before it and
/// starts a new one, as for other calendars.
async fn graph_write_occurrence(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    master_id: &str,
    scope: EditScope,
    input: &EventInput,
) -> Result<()> {
    let account = account_of(engine, cal)?;
    let client = graph_client(engine, account.id)?;
    let mut event = engine.event_from_input(input, Some(&row.event), cal)?;
    event.uid = row.uid.clone();
    match scope {
        EditScope::This => {
            event.rrule = None;
            let id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            client
                .update_event_diff(&id, &row.event, &event, &Default::default())
                .await
                .map_err(graph_err)?;
        }
        EditScope::Following => {
            let master = client
                .get_series_master(master_id)
                .await
                .map_err(graph_err)?;
            let rid = row
                .event
                .recurrence_id
                .clone()
                .unwrap_or_else(|| row.event.start.clone());
            let tz = engine.time_zone();
            if to_ms(&rid, tz) <= to_ms(&master.event.start, tz) {
                // From its first day on: all of it.
                let all =
                    graph_write_occurrence(engine, cal, row, master_id, EditScope::All, input);
                return Box::pin(all).await;
            }
            let mut fresh = input.clone();
            fresh.rrule = rule_from(&master.event, &rid, input.rrule.as_deref(), tz);
            let mut created = engine.event_from_input(&fresh, None, cal)?;
            go_on(&master.event, &rid, &row.event, &mut created, tz);
            created.attendees = master.event.attendees.clone();
            created.organizer = master.event.organizer.clone();
            // First the new series, then the end of the old one: if one of the two fails, there
            // is an event too many rather than none.
            write_create(engine, cal, &created, false).await?;
            let mut ended = master.event.clone();
            if let Some(rule) = &master.event.rrule {
                ended.rrule = Some(rrule_with_until(rule, &until_before(&rid, tz)));
            }
            client
                .update_event_diff(master_id, &master.event, &ended, &Default::default())
                .await
                .map_err(graph_err)?;
        }
        EditScope::All => {
            let master = client
                .get_series_master(master_id)
                .await
                .map_err(graph_err)?;
            let mut new = master.event.clone();
            new.summary = event.summary.clone();
            new.description = event.description.clone();
            new.location = event.location.clone();
            new.attendees = event.attendees.clone();
            new.alarms = event.alarms.clone();
            if let Some(rule) = &input.rrule {
                new.rrule = Some(rule.clone());
            }
            // The series moves as far as this occurrence was moved, and takes its length.
            let tz = engine.time_zone();
            let ms = |t: &EventTime| to_ms(t, tz);
            let shift = ms(&event.start) - ms(&row.event.start);
            let length = ms(&event.end) - ms(&event.start);
            let zone = zone_of(&master.event.start).unwrap_or(tz);
            let rid = row.event.recurrence_id.as_ref();
            let moved = Moved::new(
                wall(rid.unwrap_or(&row.event.start), zone).date(),
                wall(&row.event.start, zone),
                wall(&event.start, zone),
            );
            if moved.to_another_day() {
                let length = chrono::TimeDelta::milliseconds(length);
                moved.series(&master.event, &mut new, length, zone);
            } else if shift != 0 || length != ms(&row.event.end) - ms(&row.event.start) {
                new.start = moved_by(&master.event.start, shift);
                new.end = moved_by(&new.start, length);
            }
            client
                .update_event_diff(master_id, &master.event, &new, &Default::default())
                .await
                .map_err(graph_err)?;
        }
    }
    graph_sync_calendar(engine, &client, cal).await?;
    Ok(())
}

/// Deletes an event of a Microsoft 365 calendar, which keeps each occurrence
/// of a series as an event of its own: its row does not say that it recurs,
/// but which series it belongs to. Only that series' own id takes all of it.
async fn graph_delete(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    scope: EditScope,
) -> Result<()> {
    let account = account_of(engine, cal)?;
    let client = graph_client(engine, account.id)?;
    let id = provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
    match (graph_series_master(row), scope) {
        (Some(series), EditScope::All) => client.delete_event(&series).await.map_err(graph_err)?,
        (Some(series), EditScope::Following) => {
            let master = client.get_series_master(&series).await.map_err(graph_err)?;
            let tz = engine.time_zone();
            let from = row.event.recurrence_id.as_ref().unwrap_or(&row.event.start);
            match &master.event.rrule {
                Some(rule) if to_ms(from, tz) > to_ms(&master.event.start, tz) => {
                    let mut ended = master.event.clone();
                    ended.rrule = Some(rrule_with_until(rule, &until_before(from, tz)));
                    client
                        .update_event_diff(&series, &master.event, &ended, &Default::default())
                        .await
                        .map_err(graph_err)?;
                }
                // From its first day on: all of it.
                _ => client.delete_event(&series).await.map_err(graph_err)?,
            }
        }
        (_, EditScope::This) | (None, _) => client.delete_event(&id).await.map_err(graph_err)?,
    }
    graph_sync_calendar(engine, &client, cal).await?;
    Ok(())
}

/// Writes a changed series master / single event.
/// Gives an event that is there already a video call: Google and Microsoft 365
/// make one when they are asked to, other calendars have none.
pub(crate) async fn write_conference(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
) -> Result<()> {
    let id = |row: &EventRow| {
        provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))
    };
    match cal.kind.as_str() {
        "google" => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            // Guests hear of it with the change that comes right after it.
            let quiet = google_tells(false).with_google_meet();
            client
                .patch_event(&cal.remote_id, &id(row)?, &Default::default(), &quiet)
                .await
                .map_err(google_err)?;
        }
        "graph" => {
            let account = account_of(engine, cal)?;
            let client = graph_client(engine, account.id)?;
            let id = match graph_series_master(row) {
                Some(master) => master,
                None => id(row)?,
            };
            let teams = envelope_graph::OnlineMeetingProvider::TeamsForBusiness;
            let patch = envelope_graph::EventPatch::new()
                .set("isOnlineMeeting", true.into())
                .set("onlineMeetingProvider", teams.as_str().into());
            client.update_event(&id, &patch).await.map_err(graph_err)?;
        }
        _ => {}
    }
    Ok(())
}

async fn replace_master(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    event: &envelope_ical::Event,
) -> Result<()> {
    match cal.kind.as_str() {
        "local" | "subscription" => {
            engine.store_event(cal.id, event, None, None, None, None, false)?;
        }
        "caldav" => caldav_replace(engine, cal, row, &row.event, event).await?,
        "google" => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let mut ge = envelope_google::GoogleEvent::new(event.clone());
            ge.id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            let opts = google_tells(has_guests(&row.event, event));
            let saved = client
                .update_event(&cal.remote_id, &ge, &opts)
                .await
                .map_err(google_err)?;
            let pd = serde_json::json!({ "id": saved.id, "recurringEventId": saved.recurring_event_id, "htmlLink": saved.html_link });
            engine.store_event(
                cal.id,
                &saved.event,
                Some(&saved.id),
                saved.etag.as_deref(),
                None,
                Some(&pd),
                false,
            )?;
        }
        "graph" => {
            let account = account_of(engine, cal)?;
            let client = graph_client(engine, account.id)?;
            let master_id = row
                .provider_data
                .as_ref()
                .and_then(|p| p.get("seriesMasterId"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            match master_id {
                Some(mid) => {
                    let master = client.get_series_master(&mid).await.map_err(graph_err)?;
                    let mut new = master.event.clone();
                    new.summary = event.summary.clone();
                    new.description = event.description.clone();
                    new.location = event.location.clone();
                    new.attendees = event.attendees.clone();
                    new.alarms = event.alarms.clone();
                    if let Some(rule) = &event.rrule {
                        new.rrule = Some(rule.clone());
                    }
                    client
                        .update_event_diff(&mid, &master.event, &new, &Default::default())
                        .await
                        .map_err(graph_err)?;
                }
                None => {
                    let id = provider_id(row)
                        .ok_or_else(|| Error::Invalid("event has no server id".into()))?;
                    client
                        .update_event_diff(&id, &row.event, event, &Default::default())
                        .await
                        .map_err(graph_err)?;
                }
            }
            graph_sync_calendar(engine, &client, cal).await?;
        }
        other => return Err(Error::Invalid(format!("unsupported calendar type {other}"))),
    }
    Ok(())
}

/// Writes an event, or one occurrence of a series, to the CalDAV object that
/// has it, and tells the guests that the server does not tell. `before` is
/// what they know so far.
async fn caldav_replace(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    before: &envelope_ical::Event,
    event: &envelope_ical::Event,
) -> Result<()> {
    let account = account_of(engine, cal)?;
    let client = dav_client(engine, &account).await?;
    let href = row
        .remote_id
        .clone()
        .ok_or_else(|| Error::Invalid("event has no server copy".into()))?;
    let raw = row.raw.clone().unwrap_or_default();
    let ics = if raw.is_empty() {
        envelope_ical::create_calendar(event)
    } else {
        envelope_ical::upsert_event(&raw, event)
    }
    .map_err(|e| Error::Other(e.to_string()))?;
    let cond = row
        .etag
        .clone()
        .map(envelope_dav::Precondition::IfMatch)
        .unwrap_or_default();
    let (was_mine, mine) = (
        organized_by(before, &account),
        organized_by(event, &account),
    );
    let guests = (was_mine || mine) && has_guests(before, event);
    let server = Server::ask(&client, &cal.remote_id, &account.email, guests).await;
    let known = envelope_ical::scheduling(&raw, &event.uid).unwrap_or_default();
    let stored = server
        .store(&href, &event.uid, ics, cond, mine, Some(&known))
        .await?;
    if mine {
        tell(
            engine,
            &account,
            &server,
            &stored.said,
            event,
            Notice::Invited,
        )
        .await?;
    }
    let mut left_out = before.clone();
    left_out.attendees.retain(|a| {
        let still = |b: &envelope_ical::Attendee| b.email.eq_ignore_ascii_case(&a.email);
        !event.attendees.iter().any(still)
    });
    if was_mine {
        tell(
            engine,
            &account,
            &server,
            &known,
            &left_out,
            Notice::Uninvited,
        )
        .await?;
    }
    store_ics(engine, cal.id, &href, stored.etag.as_deref(), &stored.ics)
}

fn organized_by(event: &envelope_ical::Event, account: &AccountRow) -> bool {
    let organizer = event.organizer.as_ref();
    organizer.is_some_and(|o| o.email.eq_ignore_ascii_case(&account.email))
}

/// Whether an event has guests, or had some before it was changed.
fn has_guests(before: &envelope_ical::Event, event: &envelope_ical::Event) -> bool {
    !(before.attendees.is_empty() && event.attendees.is_empty())
}

/// Google mails the guests of an event about a change, when it is told to.
fn google_tells(guests: bool) -> envelope_google::WriteOptions {
    envelope_google::WriteOptions {
        send_updates: Some(if guests {
            envelope_google::SendUpdates::All
        } else {
            envelope_google::SendUpdates::None
        }),
        ..Default::default()
    }
}

/// One occurrence of a series as its guests know it: as it was changed on its
/// own, or as the series has it.
fn known_occurrence(
    engine: &Engine,
    series: &EventRow,
    rid: &EventTime,
) -> Result<envelope_ical::Event> {
    let tz = engine.time_zone();
    let rows = engine
        .db
        .read(|c| cdb::series_rows(c, series.calendar_id, &series.uid))?;
    let changed = rows.into_iter().find(|r| {
        let own = r.recurrence_id.as_ref();
        own.is_some_and(|own| to_ms(own, tz) == to_ms(rid, tz))
    });
    Ok(match changed {
        Some(row) => row.event,
        None => envelope_ical::occurrence_of(&series.event, rid),
    })
}

/// Writes one changed occurrence of a series.
async fn write_override(
    engine: &Engine,
    cal: &CalendarRow,
    master: &EventRow,
    existing: Option<&EventRow>,
    event: &envelope_ical::Event,
) -> Result<()> {
    match cal.kind.as_str() {
        "local" | "subscription" => {
            engine.store_event(cal.id, event, None, None, None, None, false)?;
        }
        "caldav" => {
            let rid = event.recurrence_id.as_ref().expect("override");
            let before = known_occurrence(engine, master, rid)?;
            caldav_replace(engine, cal, master, &before, event).await?;
        }
        "google" => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let master_id = provider_id(master)
                .ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            let rid = event.recurrence_id.clone().expect("override");
            let mut instance = match existing.and_then(provider_id) {
                Some(id) => match client
                    .get_event(&cal.remote_id, &id)
                    .await
                    .map_err(google_err)?
                {
                    envelope_google::EventChange::Upsert(ge) => Some(*ge),
                    _ => None,
                },
                None => client
                    .find_instance(&cal.remote_id, &master_id, &rid)
                    .await
                    .map_err(google_err)?,
            }
            .ok_or_else(|| Error::NotFound("occurrence".into()))?;
            let opts = google_tells(has_guests(&instance.event, event));
            instance.event = event.clone();
            let saved = client
                .update_event(&cal.remote_id, &instance, &opts)
                .await
                .map_err(google_err)?;
            let pd = serde_json::json!({ "id": saved.id, "recurringEventId": saved.recurring_event_id, "htmlLink": saved.html_link });
            engine.store_event(
                cal.id,
                &saved.event,
                Some(&saved.id),
                saved.etag.as_deref(),
                None,
                Some(&pd),
                false,
            )?;
        }
        "graph" => {
            let account = account_of(engine, cal)?;
            let client = graph_client(engine, account.id)?;
            let row = existing.unwrap_or(master);
            let id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            client
                .update_event_diff(&id, &row.event, event, &Default::default())
                .await
                .map_err(graph_err)?;
            graph_sync_calendar(engine, &client, cal).await?;
        }
        other => return Err(Error::Invalid(format!("unsupported calendar type {other}"))),
    }
    Ok(())
}

pub(crate) async fn write_delete(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    rid: Option<EventTime>,
    scope: EditScope,
) -> Result<()> {
    match cal.kind.as_str() {
        "ews" => return super::ews::calendar::write_delete(engine, cal, row, scope).await,
        "graph" => return graph_delete(engine, cal, row, scope).await,
        _ => {}
    }
    let scope = scope_of(row, rid.as_ref(), scope, engine.time_zone());
    match (cal.kind.as_str(), scope) {
        (_, EditScope::Following) => {
            let rid = rid.expect("series");
            let mut master = row.event.clone();
            if let Some(rule) = &master.rrule {
                master.rrule = Some(rrule_with_until(
                    rule,
                    &until_before(&rid, engine.time_zone()),
                ));
            }
            replace_master(engine, cal, row, &master).await?;
        }
        ("local" | "subscription", EditScope::This) => {
            let rid = rid.expect("series");
            let mut master = row.event.clone();
            master.exdates.push(rid.clone());
            engine.store_event(cal.id, &master, None, None, None, None, false)?;
            let tz = engine.time_zone();
            let overrides = engine.db.read(|c| cdb::series_rows(c, cal.id, &row.uid))?;
            for o in overrides
                .into_iter()
                .filter(|o| o.recurrence_id.as_ref().map(|t| to_ms(t, tz)) == Some(to_ms(&rid, tz)))
            {
                engine.db.write(|tx| cdb::delete_event_row(tx, o.id))?;
            }
        }
        ("local" | "subscription", _) => {
            let rows = engine.db.read(|c| cdb::series_rows(c, cal.id, &row.uid))?;
            engine.db.write(|tx| {
                for r in rows {
                    cdb::delete_event_row(tx, r.id)?;
                }
                Ok(())
            })?;
        }
        ("caldav", EditScope::This) => {
            let rid = rid.expect("series");
            let account = account_of(engine, cal)?;
            let client = dav_client(engine, &account).await?;
            let href = row
                .remote_id
                .clone()
                .ok_or_else(|| Error::Invalid("event has no server copy".into()))?;
            let raw = row.raw.clone().unwrap_or_default();
            let ics = envelope_ical::add_exdate(&raw, &row.uid, &rid)
                .map_err(|e| Error::Other(e.to_string()))?;
            let cond = row
                .etag
                .clone()
                .map(envelope_dav::Precondition::IfMatch)
                .unwrap_or_default();
            let day = known_occurrence(engine, row, &rid)?;
            let mine = organized_by(&day, &account);
            let guests = mine && !day.attendees.is_empty();
            let server = Server::ask(&client, &cal.remote_id, &account.email, guests).await;
            let known = envelope_ical::scheduling(&raw, &row.uid).unwrap_or_default();
            let stored = server
                .store(&href, &row.uid, ics, cond, mine, Some(&known))
                .await?;
            if mine {
                tell(engine, &account, &server, &known, &day, Notice::Cancelled).await?;
            }
            store_ics(engine, cal.id, &href, stored.etag.as_deref(), &stored.ics)?;
        }
        ("caldav", _) => {
            let account = account_of(engine, cal)?;
            let client = dav_client(engine, &account).await?;
            let href = row
                .remote_id
                .clone()
                .ok_or_else(|| Error::Invalid("event has no server copy".into()))?;
            let mine = organized_by(&row.event, &account);
            let guests = mine && !row.event.attendees.is_empty();
            let server = Server::ask(&client, &cal.remote_id, &account.email, guests).await;
            client
                .delete(&href, row.etag.as_deref())
                .await
                .map_err(dav_err)?;
            if mine {
                let raw = row.raw.as_deref().unwrap_or_default();
                let known = envelope_ical::scheduling(raw, &row.uid).unwrap_or_default();
                let cancelled = Notice::Cancelled;
                tell(engine, &account, &server, &known, &row.event, cancelled).await?;
            }
            engine
                .db
                .write(|tx| cdb::delete_by_remote(tx, cal.id, &href).map(|_| ()))?;
        }
        ("google", EditScope::This) => {
            let rid = rid.expect("series");
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let master_id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            if let Some(instance) = client
                .find_instance(&cal.remote_id, &master_id, &rid)
                .await
                .map_err(google_err)?
            {
                client
                    .delete_event(&cal.remote_id, &instance.id, &google_tells(true))
                    .await
                    .map_err(google_err)?;
            }
            let mut e = envelope_ical::Event::new(row.uid.clone(), rid.clone(), rid.clone());
            e.recurrence_id = Some(rid);
            e.status = EventStatus::Cancelled;
            engine.store_event(cal.id, &e, None, None, None, None, false)?;
        }
        ("google", _) => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            client
                .delete_event(&cal.remote_id, &id, &google_tells(true))
                .await
                .map_err(google_err)?;
            let rows = engine.db.read(|c| cdb::series_rows(c, cal.id, &row.uid))?;
            engine.db.write(|tx| {
                for r in rows {
                    cdb::delete_event_row(tx, r.id)?;
                }
                Ok(())
            })?;
        }
        (other, _) => return Err(Error::Invalid(format!("unsupported calendar type {other}"))),
    }
    Ok(())
}

/// Records the user's answer to a meeting on their calendar; with `notify`
/// the organizer is told (a reply goes out), without it the answer only
/// changes the user's copy (a proposal for a new time carried it already).
pub(crate) async fn write_respond(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    status: PartStat,
    comment: Option<&str>,
    notify: bool,
) -> Result<()> {
    match cal.kind.as_str() {
        "google" => {
            let account = account_of(engine, cal)?;
            let client = google_client(engine, account.id)?;
            let id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            let saved = client
                .respond_to_event(&cal.remote_id, &id, status, comment, &google_tells(notify))
                .await
                .map_err(google_err)?;
            let pd = serde_json::json!({ "id": saved.id, "recurringEventId": saved.recurring_event_id, "htmlLink": saved.html_link });
            engine.store_event(
                cal.id,
                &saved.event,
                Some(&saved.id),
                saved.etag.as_deref(),
                None,
                Some(&pd),
                false,
            )?;
        }
        "graph" => {
            let account = account_of(engine, cal)?;
            let client = graph_client(engine, account.id)?;
            let id =
                provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
            let response = match status {
                PartStat::Accepted => envelope_graph::EventResponse::Accept,
                PartStat::Declined => envelope_graph::EventResponse::Decline,
                _ => envelope_graph::EventResponse::TentativelyAccept,
            };
            client
                .respond_to_event(&id, response, comment, notify)
                .await
                .map_err(graph_err)?;
            graph_sync_calendar(engine, &client, cal).await?;
        }
        "ews" => {
            super::ews::calendar::write_respond(engine, cal, row, status, comment, notify).await?
        }
        _ => {
            // CalDAV and local: update our copy and e-mail an iTIP reply to the organizer.
            let mut event = row.event.clone();
            let me = engine.my_emails()?;
            let mut my_email = None;
            for a in event.attendees.iter_mut() {
                if me.contains(&a.email.to_lowercase()) {
                    a.partstat = status;
                    my_email = Some(a.email.clone());
                }
            }
            let source = match &row.raw {
                Some(r) => r.clone(),
                None => envelope_ical::create_calendar(&row.event)
                    .map_err(|e| Error::Other(e.to_string()))?,
            };
            if let (true, Some(email), Some(organizer)) =
                (notify, my_email, row.event.organizer.clone())
                && !answered_by_server(engine, cal, row, &source, &email).await?
            {
                let reply = envelope_ical::build_reply(&source, &email, status, comment)
                    .map_err(|e| Error::Other(e.to_string()))?;
                let account_id = cal
                    .account_id
                    .or_else(|| {
                        engine
                            .db
                            .read(mail::list_accounts)
                            .ok()
                            .and_then(|a| a.first().map(|a| a.id))
                    })
                    .ok_or_else(|| Error::Invalid("no account to send the reply from".into()))?;
                send_reply(
                    engine,
                    account_id,
                    &row.event.summary,
                    &organizer.email,
                    status,
                    reply,
                )
                .await?;
            }
            replace_master(engine, cal, row, &event).await?;
        }
    }
    Ok(())
}

/// Whether the server of a CalDAV calendar answers an invitation as the answer
/// is stored in `ics`, its copy of the event `row`.
async fn answered_by_server(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    ics: &str,
    me: &str,
) -> Result<bool> {
    if cal.kind != "caldav" {
        return Ok(false);
    }
    let client = dav_client(engine, &account_of(engine, cal)?).await?;
    let server = Server::ask(&client, &cal.remote_id, me, true).await;
    let said = envelope_ical::scheduling(ics, &row.uid).unwrap_or_default();
    let answers = server.teller(Some(&said.organizer)).await == ScheduleAgent::Server;
    if answers {
        engine.server_told();
    }
    Ok(answers)
}

/// Mails the guests of `event`, or of one occurrence of a series, unless their
/// server tells them. `said` is what the event on the server says about that.
async fn tell(
    engine: &Engine,
    account: &AccountRow,
    server: &Server<'_>,
    said: &envelope_ical::Scheduling,
    event: &envelope_ical::Event,
    notice: Notice,
) -> Result<()> {
    let mut to = Vec::new();
    for guest in &event.attendees {
        if guest.email.eq_ignore_ascii_case(&account.email) {
            continue;
        }
        let told = said.guests.get(&guest.email.to_lowercase());
        match server.teller(told).await {
            ScheduleAgent::Client => to.push(crate::model::Address::new(
                guest.name.clone(),
                guest.email.clone(),
            )),
            ScheduleAgent::Server => engine.server_told(),
            ScheduleAgent::Nobody => {}
        }
    }
    if to.is_empty() {
        return Ok(());
    }
    send_itip(engine, account, event, notice, to).await
}

/// What the guests of an event are told by mail.
#[derive(Clone, Copy)]
enum Notice {
    /// They are invited, or something has changed.
    Invited,
    /// It does not take place.
    Cancelled,
    /// It takes place without them.
    Uninvited,
}

/// E-mails an iTIP message to guests of an event, or of one occurrence of a
/// series (when it has a recurrence id).
async fn send_itip(
    engine: &Engine,
    account: &AccountRow,
    event: &envelope_ical::Event,
    notice: Notice,
    recipients: Vec<crate::model::Address>,
) -> Result<()> {
    // Its notes can be somebody else's: of an event that was copied, or came
    // out of a file.
    let notes = event.description_html.clone();
    let description_html =
        tokio::task::spawn_blocking(move || notes.as_deref().and_then(crate::quoted::clean))
            .await
            .map_err(|e| Error::Other(e.to_string()))?;
    let event = &envelope_ical::Event {
        description_html,
        ..event.clone()
    };
    let ics = match notice {
        Notice::Invited => envelope_ical::build_request(std::slice::from_ref(event)),
        Notice::Cancelled => envelope_ical::build_cancel(event, None),
        Notice::Uninvited => envelope_ical::build_uninvite(event),
    }
    .map_err(|e| Error::Other(e.to_string()))?;
    let (label, locale) = invitation_locale::subject_text(engine, notice);
    let tz = engine.time_zone();
    let when = chrono::DateTime::from_timestamp_millis(to_ms(&event.start, tz))
        .map(|d| invitation_locale::format_date(&d.with_timezone(&tz), locale))
        .unwrap_or_default();
    let method = match notice {
        Notice::Invited => "REQUEST",
        Notice::Cancelled | Notice::Uninvited => "CANCEL",
    };
    let out = crate::compose::Outgoing {
        from: crate::model::Address::new(Some(account.name.clone()), account.email.clone()),
        to: recipients,
        subject: format!("{label}: {} @ {when}", event.summary),
        html: format!(
            "<p><b>{}</b></p><p>{when}{}</p><p>{}</p>",
            html_escape::encode_text(&event.summary),
            event
                .location
                .as_deref()
                .map(|l| format!(" · {}", html_escape::encode_text(l)))
                .unwrap_or_default(),
            html_escape::encode_text(event.description.as_deref().unwrap_or(""))
        ),
        calendar: Some((method.to_string(), ics)),
        ..Default::default()
    };
    queue_mail(engine, account.id, out).await
}

pub(crate) async fn send_reply(
    engine: &Engine,
    account_id: i64,
    summary: &str,
    organizer: &str,
    status: PartStat,
    ics: String,
) -> Result<()> {
    let account = engine.account_row(account_id)?;
    let verb = match status {
        PartStat::Accepted => "Accepted",
        PartStat::Declined => "Declined",
        _ => "Tentative",
    };
    let out = crate::compose::Outgoing {
        from: crate::model::Address::new(Some(account.name.clone()), account.email.clone()),
        to: vec![crate::model::Address::new(None, organizer.to_string())],
        subject: format!("{verb}: {summary}"),
        html: format!(
            "<p>{} has {} this invitation.</p>",
            html_escape::encode_text(&account.name),
            verb.to_lowercase()
        ),
        calendar: Some(("REPLY".into(), ics)),
        ..Default::default()
    };
    queue_mail(engine, account_id, out).await
}

/// Answers a meeting on a Microsoft calendar tentatively (or declines it)
/// and proposes `start`–`end` instead; Microsoft 365 sends both to the
/// organizer.
pub(crate) async fn graph_propose(
    engine: &Engine,
    cal: &CalendarRow,
    row: &EventRow,
    status: PartStat,
    start: chrono::DateTime<Utc>,
    end: chrono::DateTime<Utc>,
    comment: Option<&str>,
) -> Result<()> {
    let account = account_of(engine, cal)?;
    let client = graph_client(engine, account.id)?;
    let id = provider_id(row).ok_or_else(|| Error::Invalid("event has no server id".into()))?;
    let response = if status == PartStat::Declined {
        envelope_graph::EventResponse::Decline
    } else {
        envelope_graph::EventResponse::TentativelyAccept
    };
    client
        .propose_new_time(&id, response, start, end, comment)
        .await
        .map_err(graph_err)?;
    graph_sync_calendar(engine, &client, cal).await?;
    Ok(())
}

/// A time span as the mail about an event writes it, on the clocks of the
/// person's zone: "Thursday, November 5, 2026 11:00 – 12:00 (Europe/Istanbul)".
pub(crate) fn span_text(start: i64, end: i64, tz: Tz) -> String {
    let at = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&tz));
    let (Some(from), Some(to)) = (at(start), at(end)) else {
        return String::new();
    };
    let to_text = if from.date_naive() == to.date_naive() {
        to.format("%H:%M").to_string()
    } else {
        to.format("%A, %B %-d, %Y %H:%M").to_string()
    };
    format!(
        "{} – {to_text} ({})",
        from.format("%A, %B %-d, %Y %H:%M"),
        tz.name()
    )
}

/// The note someone wrote to a proposal or its answer, as a paragraph of
/// the mail.
fn note_html(comment: Option<&str>) -> String {
    comment
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| {
            format!(
                "<p>“{}”</p>",
                html_escape::encode_text(c).replace('\n', "<br>")
            )
        })
        .unwrap_or_default()
}

/// E-mails an attendee's proposal of a new time (an iTIP `COUNTER`) to the
/// organizer. `when` is the proposed time in words.
pub(crate) async fn send_counter(
    engine: &Engine,
    account_id: i64,
    summary: &str,
    organizer: &str,
    when: &str,
    comment: Option<&str>,
    ics: String,
) -> Result<()> {
    let account = engine.account_row(account_id)?;
    let out = crate::compose::Outgoing {
        from: crate::model::Address::new(Some(account.name.clone()), account.email.clone()),
        to: vec![crate::model::Address::new(None, organizer.to_string())],
        subject: format!("New time proposed: {summary}"),
        html: format!(
            "<p>{} has proposed a new time for {}:</p><p><b>{}</b></p>{}",
            html_escape::encode_text(&account.name),
            html_escape::encode_text(summary),
            html_escape::encode_text(when),
            note_html(comment)
        ),
        calendar: Some(("COUNTER".into(), ics)),
        ..Default::default()
    };
    queue_mail(engine, account_id, out).await
}

/// E-mails the organizer's refusal of a proposed time (an iTIP
/// `DECLINECOUNTER`) to the attendee who proposed it. `when` is the time
/// the event keeps, in words.
pub(crate) async fn send_decline_counter(
    engine: &Engine,
    account_id: i64,
    summary: &str,
    attendee: &crate::model::Address,
    when: &str,
    comment: Option<&str>,
    ics: String,
) -> Result<()> {
    let account = engine.account_row(account_id)?;
    let out = crate::compose::Outgoing {
        from: crate::model::Address::new(Some(account.name.clone()), account.email.clone()),
        to: vec![attendee.clone()],
        subject: format!("New time declined: {summary}"),
        html: format!(
            "<p>{} has declined the new time you proposed for {}. It stays at:</p><p><b>{}</b></p>{}",
            html_escape::encode_text(&account.name),
            html_escape::encode_text(summary),
            html_escape::encode_text(when),
            note_html(comment)
        ),
        calendar: Some(("DECLINECOUNTER".into(), ics)),
        ..Default::default()
    };
    queue_mail(engine, account_id, out).await
}

/// Puts a mail about an event into the outbox.
async fn queue_mail(engine: &Engine, account_id: i64, out: crate::compose::Outgoing) -> Result<()> {
    let rendered = crate::compose::render(&out)?;
    let meta = crate::db::misc::OutboxMeta {
        from: out.from.email.clone(),
        recipients: rendered.recipients.clone(),
        to: out.to.clone(),
        subject: out.subject.clone(),
        message_id: rendered.message_id.clone(),
        ..Default::default()
    };
    let send_at = now_ms() + engine.mail_delay().as_millis() as i64;
    let id = engine.db.write(|tx| {
        crate::db::misc::outbox_add(tx, account_id, None, &rendered.mime, &meta, send_at)
    })?;
    engine.mail_was_queued(id);
    engine.outbox_wake.notify_one();
    engine.emit(EngineEvent::OutboxChanged);
    // The calendar has the change already: those it concerns should hear of it even if this
    // machine is gone in a moment.
    let _ = engine.stored(crate::mail_api::SEND_STORE_PATIENCE).await;
    Ok(())
}

#[cfg(test)]
mod google_tests;
#[cfg(test)]
mod graph_tests;
