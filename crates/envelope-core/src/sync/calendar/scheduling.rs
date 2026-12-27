//! Who tells the people in an event on a CalDAV server about it. Envelope
//! mails them, for not every server does. Many do, though, as an event is
//! stored (RFC 6638), and then a mail of Envelope's would be the second one.
//!
//! So the events that Envelope creates say that it tells their guests
//! (`SCHEDULE-AGENT=CLIENT`): its mail waits in the outbox like any other, and
//! can be stopped there. Guests of whom an event says nothing were invited by
//! the server, for another program, and stay the server's: told that somebody
//! else does it from now on, a server calls the event off for them.

use envelope_dav::{DavClient, DavError, Precondition, ServiceType};
use envelope_ical::{ScheduleAgent, Scheduling, Told};
use tokio::sync::OnceCell;

use super::dav_err;
use crate::error::{Error, Result};

/// The server of a calendar, as far as it tells people about events.
pub(super) struct Server<'a> {
    client: &'a DavClient,
    calendar: &'a str,
    /// The address of the person whose calendar it is.
    me: &'a str,
    /// It tells people by itself, unless an event says that somebody else does.
    pub(super) automatic: bool,
    knows_me: OnceCell<bool>,
}

/// An event as the server has it, now that it was stored.
pub(super) struct Stored {
    pub(super) etag: Option<String>,
    pub(super) ics: String,
    pub(super) said: Scheduling,
}

impl<'a> Server<'a> {
    /// Asks the server of `calendar`, if there is `anybody` to tell.
    pub(super) async fn ask(
        client: &'a DavClient,
        calendar: &'a str,
        me: &'a str,
        anybody: bool,
    ) -> Server<'a> {
        let automatic = anybody
            && client.schedules(calendar).await.unwrap_or_else(|e| {
                tracing::debug!("a calendar server does not say whether it invites guests: {e}");
                false
            });
        Server {
            client,
            calendar,
            me,
            automatic,
            knows_me: OnceCell::new(),
        }
    }

    /// Who tells somebody, of whom the event as the server has it says `told`.
    pub(super) async fn teller(&self, told: Option<&Told>) -> ScheduleAgent {
        use ScheduleAgent::{Client, Server};
        let Some(told) = told else {
            return Client;
        };
        match (told.by, told.reached) {
            (Server, _) if !self.automatic => Client,
            (Server, Some(true)) => Server,
            // It tried and could not: it may have no way to send mail.
            (Server, Some(false)) => Client,
            // Many servers do not say. They only look after the events of
            // people whose address they know.
            (Server, None) if *self.knows_me.get_or_init(|| self.look_me_up()).await => Server,
            (Server, None) => Client,
            (by, _) => by,
        }
    }

    async fn look_me_up(&self) -> bool {
        let found = self
            .client
            .discover_from(self.calendar, ServiceType::CalDav)
            .await;
        match found {
            Ok(person) => person
                .calendar_user_addresses
                .iter()
                .any(|a| a.eq_ignore_ascii_case(self.me)),
            Err(e) => {
                tracing::debug!("a calendar server does not say whom it knows: {e}");
                false
            }
        }
    }

    /// Stores the event `uid` at `href`. `mine`: the person organizes it;
    /// `known`: what the event said so far, when it is there already.
    pub(super) async fn store(
        &self,
        href: &str,
        uid: &str,
        ics: String,
        condition: Precondition,
        mine: bool,
        known: Option<&Scheduling>,
    ) -> Result<Stored> {
        let read = |ics: &str| {
            envelope_ical::scheduling(ics, uid).map_err(|e| Error::Other(e.to_string()))
        };
        let mut said = read(&ics)?;
        if !self.automatic {
            let etag = self.client.put(href, &ics, condition).await;
            return Ok(Stored {
                etag: etag.map_err(dav_err)?,
                ics,
                said,
            });
        }
        self.claim(&mut said, mine, known);
        let marked = envelope_ical::set_scheduling(&ics, uid, &said)
            .map_err(|e| Error::Other(e.to_string()))?;
        let mut written = &marked;
        let mut etag = self.client.put(href, &marked, condition.clone()).await;
        if marked != ics && etag.as_ref().is_err_and(refused) {
            // It does not take the event with that word: then it tells people itself.
            written = &ics;
            etag = self.client.put(href, &ics, condition).await;
        }
        let etag = etag.map_err(dav_err)?;
        // Some servers drop what they do not know, and tell people after all. What the server
        // has now also says whom it reached.
        let there = match self.client.get(href).await {
            Ok(there) => read(&there.data).ok().map(|said| Stored {
                etag: there.etag.or_else(|| etag.clone()),
                ics: there.data,
                said,
            }),
            Err(e) => {
                tracing::debug!("an event cannot be read again: {e}");
                None
            }
        };
        match there {
            Some(there) => Ok(there),
            None => Ok(Stored {
                etag,
                said: read(written)?,
                ics: written.clone(),
            }),
        }
    }

    /// Says whom Envelope tells from now on: all the guests of an event that
    /// has none of the server's, or the organizer of somebody else's event that
    /// Envelope puts into the calendar.
    fn claim(&self, said: &mut Scheduling, mine: bool, known: Option<&Scheduling>) {
        if !mine {
            if known.is_none() {
                said.organizer.by = ScheduleAgent::Client;
            }
            return;
        }
        let me = self.me.to_lowercase();
        let of_the_server = known.is_some_and(|known| {
            let mut guests = known.guests.iter().filter(|(guest, _)| **guest != me);
            guests.any(|(_, told)| told.by == ScheduleAgent::Server)
        });
        for (guest, told) in said.guests.iter_mut().filter(|(guest, _)| **guest != me) {
            told.by = match known.and_then(|known| known.guests.get(guest)) {
                Some(before) => before.by,
                None if of_the_server => ScheduleAgent::Server,
                None => ScheduleAgent::Client,
            };
        }
    }
}

/// Whether a server does not take an event because of what is in it.
fn refused(e: &DavError) -> bool {
    match e {
        DavError::Forbidden { .. } | DavError::Conflict { .. } => true,
        DavError::Http { status, .. } => (400..500).contains(status) || *status == 501,
        _ => false,
    }
}
