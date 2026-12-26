//! Calendars subscribed to by URL (`webcal:` and `https:` iCalendar
//! feeds): read-only, fetched again every few hours, and only stored again
//! when the feed changed.

use std::time::Duration;

use chrono_tz::Tz;
use envelope_net::BodyError;
use sha2::{Digest, Sha256};

use crate::calendar::CalendarView;
use crate::db::calendar::{self as cdb, CalendarRow};
use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::EngineEvent;

/// How often a feed is fetched again.
const REFRESH: i64 = 6 * 3600 * 1000;
/// Feeds larger than this are refused.
const MAX_FEED: usize = 20 * 1024 * 1024;

const COLORS: &[&str] = &[
    "#1a9b8c", "#d48a1c", "#cc4f8e", "#8a5bd6", "#3e9a4a", "#d0453b",
];

/// `webcal://` is `https://` for every server that still offers it.
pub(crate) fn feed_url(input: &str) -> Result<url::Url> {
    let trimmed = input.trim();
    let text = if let Some(rest) = trimmed
        .strip_prefix("webcals://")
        .or_else(|| trimmed.strip_prefix("webcal://"))
    {
        format!("https://{rest}")
    } else if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let url = url::Url::parse(&text)
        .map_err(|_| Error::Invalid("This is not a calendar address.".into()))?;
    if !matches!(url.scheme(), "https" | "http") || url.host_str().is_none() {
        return Err(Error::Invalid("This is not a calendar address.".into()));
    }
    Ok(url)
}

fn url_input_is_webcal(input: &str) -> bool {
    input.trim().to_ascii_lowercase().starts_with("webcal://")
}

fn http() -> Result<reqwest::Client> {
    envelope_net::http()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(15))
        .user_agent(concat!("Envelope/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| Error::Other(e.to_string()))
}

/// A fetched feed, or `None` when it did not change since `state`.
struct Feed {
    /// As they came, not copied: they count as an answer until they are
    /// dropped, also while they wait to be read.
    bytes: bytes::Bytes,
    etag: Option<String>,
    modified: Option<String>,
}

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    state: &cdb::CalendarSyncState,
) -> Result<Option<Feed>> {
    let mut request = client.get(url).header("Accept", "text/calendar, */*;q=0.5");
    if let Some(etag) = &state.ctag {
        request = request.header("If-None-Match", etag);
    }
    if let Some(modified) = &state.sync_token {
        request = request.header("If-Modified-Since", modified);
    }
    let response = request
        .send()
        .await
        .map_err(|e| Error::Network(e.to_string()))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(Error::Invalid(
            "This calendar is private; its address needs a password.".into(),
        ));
    }
    if !status.is_success() {
        return Err(Error::Network(format!(
            "the calendar server answered {status}"
        )));
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (etag, modified) = (header("etag"), header("last-modified"));
    let bytes = envelope_net::read_limited(response, MAX_FEED)
        .await
        .map_err(|e| match e {
            BodyError::TooLarge(_) => {
                Error::Invalid("This calendar is too large to subscribe to.".into())
            }
            BodyError::Http(e) => Error::Network(e.to_string()),
        })?;
    Ok(Some(Feed {
        bytes,
        etag,
        modified,
    }))
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The parsed feed (legacy character sets decoded) and its events as they
/// are stored: times in unnamed zones fixed, the feed's own alarms dropped.
fn feed_calendar(
    feed: &Feed,
    tz: Tz,
) -> Result<(envelope_ical::CalendarData, Vec<envelope_ical::Event>)> {
    let mut data = envelope_ical::parse_calendar_bytes(&feed.bytes)
        .map_err(|_| Error::Invalid("This address does not lead to a calendar.".into()))?;
    let events = std::mem::take(&mut data.events)
        .into_iter()
        .map(|mut e| {
            crate::files::utc_where_unknown(&mut e, &data.tz, tz);
            // A feed's own alarms would remind of things nobody asked for.
            e.alarms.clear();
            e
        })
        .collect();
    Ok((data, events))
}

/// The feed's own name, if it has one.
fn feed_name(data: &envelope_ical::CalendarData) -> Option<String> {
    data.components
        .iter()
        .find(|c| c.is("VCALENDAR"))
        .and_then(|c| c.value("X-WR-CALNAME"))
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
}

/// Fetches a subscribed calendar and stores its events when they changed.
async fn refresh_one(engine: &Engine, client: &reqwest::Client, cal: &CalendarRow) -> Result<bool> {
    let mut state = cal.sync_state.clone();
    let Some(feed) = fetch(client, &cal.remote_id, &state).await? else {
        state.last_sync = Some(now_ms());
        engine
            .db
            .write(|tx| cdb::set_calendar_sync_state(tx, cal.id, &state))?;
        return Ok(false);
    };
    let hash = digest(&feed.bytes);
    let changed = state.cursor.as_deref() != Some(hash.as_str());
    if changed {
        let tz = engine.time_zone();
        let (_, events) = engine.heavy(|| feed_calendar(&feed, tz)).await??;
        engine.replace_events(cal.id, &events)?;
    }
    state.ctag = feed.etag;
    state.sync_token = feed.modified;
    state.cursor = Some(hash);
    state.last_sync = Some(now_ms());
    engine
        .db
        .write(|tx| cdb::set_calendar_sync_state(tx, cal.id, &state))?;
    Ok(changed)
}

/// Keeps subscribed calendars up to date in the background.
pub(crate) fn spawn(engine: Engine) {
    engine.clone().spawn(async move {
        loop {
            let feeds: Vec<CalendarRow> = engine
                .db
                .read(cdb::list_calendars)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| c.kind == "subscription")
                .collect();
            let next = feeds
                .iter()
                .filter_map(|c| c.sync_state.last_sync)
                .map(|t| t + REFRESH)
                .filter(|t| *t > now_ms())
                .min();
            let due: Vec<CalendarRow> = feeds
                .into_iter()
                .filter(|c| {
                    c.sync_state
                        .last_sync
                        .is_none_or(|t| now_ms() - t >= REFRESH)
                })
                .collect();
            let any_due = !due.is_empty();
            if any_due {
                engine.round(Box::pin(refresh(&engine, due))).await;
            }
            // Most mailboxes of a server have none, or none due: a new one
            // was just fetched, so its turn comes after this wait at the
            // earliest.
            let wait = if engine.hosted && !any_due {
                next.map_or(Duration::from_millis(REFRESH as u64), super::until)
                    .max(Duration::from_secs(60))
            } else {
                Duration::from_secs(15 * 60)
            };
            tokio::select! {
                _ = engine.shutdown.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
}

/// Fetches the feeds that are `due`.
async fn refresh(engine: &Engine, due: Vec<CalendarRow>) {
    let Ok(client) = http() else {
        return;
    };
    for cal in due {
        match crate::heavy::guarded(refresh_one(engine, &client, &cal)).await {
            Ok(true) => engine.emit(EngineEvent::CalendarChanged {
                calendar_ids: vec![cal.id],
            }),
            Ok(false) => {}
            Err(e) => {
                tracing::info!(calendar = cal.id, "subscribed calendar not refreshed: {e}")
            }
        }
    }
}

impl Engine {
    /// Subscribes to the calendar at `url` and returns it, with its events
    /// already fetched.
    pub async fn subscribe_calendar(&self, url: &str) -> Result<CalendarView> {
        let input_url = url;
        let url = feed_url(url)?;
        let address = url.to_string();
        let webcal = url_input_is_webcal(input_url);
        let plain = address.replacen("https://", "http://", 1);
        if self.db.read(cdb::list_calendars)?.iter().any(|c| {
            c.kind == "subscription" && (c.remote_id == address || (webcal && c.remote_id == plain))
        }) {
            return Err(Error::Invalid(
                "You are already subscribed to this calendar.".into(),
            ));
        }
        let client = http()?;
        let (address, feed) = match fetch(&client, &address, &Default::default()).await {
            Ok(feed) => (address, feed),
            // webcal: names no protocol; older servers only answer plain HTTP.
            Err(Error::Network(_)) if webcal => {
                let feed = fetch(&client, &plain, &Default::default()).await?;
                (plain, feed)
            }
            Err(e) => return Err(e),
        };
        let feed = feed.ok_or_else(|| Error::Network("the calendar server sent nothing".into()))?;
        let tz = self.time_zone();
        let (data, events) = self.heavy(|| feed_calendar(&feed, tz)).await??;
        let name =
            feed_name(&data).unwrap_or_else(|| url.host_str().unwrap_or("Calendar").to_owned());
        let count = self.db.read(cdb::calendar_count)?;
        let color = COLORS[count as usize % COLORS.len()];
        let id = self
            .db
            .write(|tx| cdb::create_subscription(tx, &address, &name, color))?;
        let cal = self.db.read(|c| cdb::get_calendar(c, id))?;
        // Store what was just fetched instead of asking again.
        self.replace_events(id, &events)?;
        let state = cdb::CalendarSyncState {
            ctag: feed.etag,
            sync_token: feed.modified,
            cursor: Some(digest(&feed.bytes)),
            last_sync: Some(now_ms()),
        };
        self.db
            .write(|tx| cdb::set_calendar_sync_state(tx, id, &state))?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![id],
        });
        self.calendars()?
            .into_iter()
            .find(|c| c.id == cal.id)
            .ok_or_else(|| Error::NotFound("calendar".into()))
    }

    /// Fetches a subscribed calendar now.
    pub async fn refresh_subscription(&self, calendar_id: i64) -> Result<()> {
        let cal = self.db.read(|c| cdb::get_calendar(c, calendar_id))?;
        if cal.kind != "subscription" {
            return Err(Error::Invalid(
                "This calendar is not a subscription.".into(),
            ));
        }
        if refresh_one(self, &http()?, &cal).await? {
            self.emit(EngineEvent::CalendarChanged {
                calendar_ids: vec![calendar_id],
            });
        }
        Ok(())
    }

    /// Stops a subscription and removes its events.
    pub fn unsubscribe_calendar(&self, calendar_id: i64) -> Result<()> {
        let cal = self.db.read(|c| cdb::get_calendar(c, calendar_id))?;
        if cal.kind != "subscription" {
            return Err(Error::Invalid(
                "Only subscribed calendars can be removed here.".into(),
            ));
        }
        self.db.write(|tx| cdb::delete_calendar(tx, calendar_id))?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![calendar_id],
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_calendar_addresses() {
        assert_eq!(
            feed_url("webcal://example.com/cal.ics").unwrap().as_str(),
            "https://example.com/cal.ics"
        );
        assert_eq!(
            feed_url(" webcals://example.com/a ").unwrap().as_str(),
            "https://example.com/a"
        );
        assert_eq!(
            feed_url("calendar.example.org/h.ics").unwrap().as_str(),
            "https://calendar.example.org/h.ics"
        );
        assert_eq!(
            feed_url("http://example.com/x.ics").unwrap().scheme(),
            "http"
        );
        assert!(feed_url("ftp://example.com/x.ics").is_err());
        assert!(feed_url("file:///etc/passwd").is_err());
        assert!(feed_url("").is_err());
    }
}
