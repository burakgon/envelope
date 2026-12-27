//! The outbox: delayed (undo window), scheduled and offline sending.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use tokio::time::Instant;

use crate::db::misc::{self, OutboxRow, PendingOp};
use crate::db::{mail, now_ms};
use crate::engine::{Engine, STORE_PATIENCE};
use crate::error::{Error, Result};
use crate::model::*;
use crate::smtp::{self, SmtpAuth};

/// Providers whose SMTP servers file sent mail into the Sent folder themselves.
const AUTO_SAVES_SENT: &[&str] = &["gmail", "outlook", "yahoo", "aol"];

/// Tries of a message that cannot reach the server, half a minute apart at first and a quarter of
/// an hour at most (an hour in all), before it is given up as not sent.
const MAX_ATTEMPTS: i64 = 8;

/// How long a message that may have been sent is looked for in Sent before the person is asked.
/// It still counts as sent if it turns up later.
const CHECK_FOR: Duration = Duration::from_secs(90);
/// The same while its account is not in sync, so that nothing can turn up.
const CHECK_AT_MOST: Duration = Duration::from_secs(600);
/// How often its account is synced for it meanwhile.
const CHECK_EVERY: Duration = Duration::from_secs(20);

/// Each message is in memory as a whole while it goes out. Large ones of several accounts go side
/// by side only as long as they are not more than this together.
const LARGE_TOGETHER: usize = 64 << 20;
/// The size of a message that waits for none of another account.
const SMALL: usize = 1 << 20;

/// Time between tries of a message that waits for the mailbox to be stored.
const STORE_RETRY_MS: i64 = 15_000;

const INTERRUPTED: &str =
    "Envelope was interrupted while sending this message. It may have been sent.";
const ANSWER_LOST: &str =
    "The connection broke off as this message was being sent. It may have been sent.";
const NOT_STORED: &str = "Envelope can’t reach its storage right now. The message waits, and goes out as soon as it can.";

pub(crate) fn spawn_scheduler(engine: Engine) {
    engine.clone().spawn_sending(async move {
        let mut checks = Checks::default();
        let mut under_way = UnderWay::default();
        while !engine.shutdown.is_cancelled() {
            let look_again = checks.look(&engine, &under_way);
            let wait = match under_way.send_due(&engine) {
                Ok(Some(t)) if engine.hosted => super::until(t).max(Duration::from_millis(50)),
                Ok(Some(t)) => Duration::from_millis((t - now_ms()).clamp(50, 60_000) as u64),
                Ok(None) if engine.hosted => super::RESTING,
                Ok(None) => Duration::from_secs(60),
                Err(e) => {
                    tracing::warn!("the outbox cannot be read: {e}");
                    Duration::from_secs(60)
                }
            };
            tokio::select! {
                _ = engine.shutdown.cancelled() => {}
                _ = engine.outbox_wake.notified() => {}
                Some(account) = under_way.sends.next() => {
                    under_way.accounts.remove(&account);
                }
                _ = tokio::time::sleep(look_again.map_or(wait, |l| l.min(wait))) => {}
            }
        }
        // What is being handed over comes to its end. Nothing else leaves.
        while under_way.sends.next().await.is_some() {}
    });
}

/// The messages being handed to servers: one of each account at a time, so that a server that takes
/// its time holds up the mail of its own account only.
#[derive(Default)]
struct UnderWay {
    /// Each gives its account when it is through.
    sends: FuturesUnordered<BoxFuture<'static, i64>>,
    /// Which message of each account, and its size.
    accounts: HashMap<i64, (i64, usize)>,
}

impl UnderWay {
    /// Begins to send what is due. When the next one is.
    fn send_due(&mut self, engine: &Engine) -> Result<Option<i64>> {
        let now = now_ms();
        for due in engine.db.read(|c| misc::outbox_due(c, now))? {
            // One that has to wait here is looked at again when another is through.
            if self.accounts.contains_key(&due.account_id) || !self.has_room(due.size) {
                continue;
            }
            let row = engine.db.read(|c| misc::outbox_get(c, due.id))?;
            let Some(row) = row.filter(|r| r.state == "queued" && r.send_at <= now) else {
                continue;
            };
            let engine = engine.clone();
            self.accounts.insert(due.account_id, (due.id, due.size));
            self.sends.push(Box::pin(async move {
                send_one(&engine, row).await;
                due.account_id
            }));
        }
        engine.db.read(|c| misc::outbox_next_time(c, now))
    }

    fn has_room(&self, size: usize) -> bool {
        let sizes = self.accounts.values().map(|(_, size)| *size);
        let large: usize = sizes.filter(|size| *size > SMALL).sum();
        size <= SMALL || large == 0 || large + size <= LARGE_TOGETHER
    }

    fn has(&self, id: i64) -> bool {
        self.accounts.values().any(|(message, _)| *message == id)
    }
}

/// The messages being looked for: since when, and when their account was last synced for them.
#[derive(Default)]
struct Checks(HashMap<i64, (Instant, Instant)>);

impl Checks {
    /// Looks whether messages that may have been sent have turned up in Sent, and asks the person
    /// about those that did not for a while. None is sent again unless the person says so. When to
    /// look again, if nothing happens before.
    fn look(&mut self, engine: &Engine, under_way: &UnderWay) -> Option<Duration> {
        let mut unclear = match engine.db.read(misc::outbox_unclear) {
            Ok(unclear) => unclear,
            Err(e) => {
                tracing::warn!("the outbox cannot be read: {e}");
                return Some(CHECK_EVERY);
            }
        };
        // How it goes with those that are being sent will be known.
        unclear.retain(|u| u.state != "sending" || !under_way.has(u.id));
        engine
            .outbox_checks
            .store(!unclear.is_empty(), Ordering::Relaxed);
        // Envelope stopped while it was sending (a crash, a machine that is gone), or could not
        // write down how it went.
        let cut_off: Vec<i64> = unclear
            .iter()
            .filter(|u| u.state == "sending")
            .map(|u| u.id)
            .collect();
        if !cut_off.is_empty() {
            if let Err(e) = engine
                .db
                .write(|tx| misc::outbox_interrupted(tx, &cut_off, INTERRUPTED))
            {
                tracing::error!("the outbox cannot be written: {e}");
                return Some(CHECK_EVERY);
            }
            engine.emit(EngineEvent::OutboxChanged);
        }
        self.0
            .retain(|id, _| unclear.iter().any(|u| u.id == *id && u.state != "unsure"));
        let mut next = None;
        for u in unclear {
            let settled = if u.arrived {
                arrived(engine, &u)
            } else if u.state == "unsure" {
                Ok(true)
            } else {
                self.missing(engine, &u)
            };
            match settled {
                Ok(true) => {}
                Ok(false) => next = Some(CHECK_EVERY),
                Err(e) => {
                    tracing::warn!("a message that may have been sent cannot be settled: {e}");
                    next = Some(CHECK_EVERY);
                }
            }
        }
        next
    }

    /// It is not in Sent so far. True once there is nothing more to wait for.
    fn missing(&mut self, engine: &Engine, u: &misc::Unclear) -> Result<bool> {
        let now = Instant::now();
        let (since, synced) = self.0.entry(u.id).or_insert_with(|| {
            engine.wake(u.account_id);
            (now, now)
        });
        let limit = match engine.sync_state(u.account_id) {
            SyncState::Idle => CHECK_FOR,
            _ => CHECK_AT_MOST,
        };
        if now.duration_since(*since) < limit {
            if now.duration_since(*synced) >= CHECK_EVERY {
                *synced = now;
                engine.wake(u.account_id);
            }
            return Ok(false);
        }
        if engine
            .db
            .write(|tx| misc::outbox_give_up_checking(tx, u.id))?
        {
            engine.emit(EngineEvent::OutboxChanged);
            engine.emit(EngineEvent::SendUnclear {
                outbox_id: u.id,
                subject: u.meta.subject.clone(),
            });
        }
        Ok(true)
    }
}

/// It is in Sent: it was sent, and that is that.
fn arrived(engine: &Engine, u: &misc::Unclear) -> Result<bool> {
    if let Some(row) = engine.db.read(|c| misc::outbox_get(c, u.id))? {
        after_sent(engine, &row, true)?;
        engine.emit(EngineEvent::OutboxChanged);
    }
    Ok(true)
}

async fn smtp_auth(
    engine: &Engine,
    account: &mail::AccountRow,
    server: &ServerConfig,
    force: bool,
) -> Result<SmtpAuth> {
    let user = if server.username.is_empty() {
        account.email.clone()
    } else {
        server.username.clone()
    };
    match account.config.auth {
        AuthMethod::Password => Ok(SmtpAuth::Password {
            user,
            password: engine
                .secrets
                .get(&crate::secrets::password_key(account.id))
                .await?
                .ok_or_else(|| Error::Auth("password missing".into()))?,
        }),
        _ => Ok(SmtpAuth::XOAuth2 {
            user: account.email.clone(),
            token: engine.tokens.access_token(account.id, force).await?,
        }),
    }
}

async fn deliver(engine: &Engine, row: &OutboxRow) -> Result<()> {
    let account = engine.account_row(row.account_id)?;
    match account.kind {
        AccountKind::Imap | AccountKind::Gmail => {
            let server = account
                .config
                .smtp
                .clone()
                .ok_or_else(|| Error::Invalid("no outgoing (SMTP) server configured".into()))?;
            let auth = smtp_auth(engine, &account, &server, false).await?;
            let result = smtp::send(
                &server,
                &auth,
                account.config.accept_invalid_certs,
                &row.meta.from,
                &row.meta.recipients,
                &row.mime,
            )
            .await;
            match result {
                Err(e) if e.is_auth() && account.config.auth != AuthMethod::Password => {
                    let auth = smtp_auth(engine, &account, &server, true).await?;
                    smtp::send(
                        &server,
                        &auth,
                        account.config.accept_invalid_certs,
                        &row.meta.from,
                        &row.meta.recipients,
                        &row.mime,
                    )
                    .await
                }
                other => other,
            }
        }
        AccountKind::Microsoft => {
            let (mime, meta) = (&row.mime, &row.meta);
            crate::sync::graph::send(engine, account.id, mime, &meta.recipients).await?;
            crate::sync::graph::check_sender(engine, &account, &meta.from, &meta.message_id);
            Ok(())
        }
        // `SendAndSaveCopy` files the sent copy in Sent Items.
        AccountKind::Exchange => {
            crate::sync::ews::send(engine, &account, &row.mime, &row.meta.recipients).await
        }
    }
}

async fn send_one(engine: &Engine, row: OutboxRow) {
    let id = row.id;
    let waited = row.error.as_deref() == Some(NOT_STORED);
    // It has waited for the store already: that is asked first, so that the message does not go
    // back and forth.
    if waited && stored(engine).await != Some(true) {
        hold(engine, &row, now_ms() + STORE_RETRY_MS, Some(NOT_STORED));
        return;
    }
    match engine.db.write(|tx| misc::outbox_claim(tx, &row)) {
        Ok(true) => {}
        // Stopped, or moved to another time, since it was read.
        Ok(false) => return,
        Err(e) => {
            // Unless it is written down that it is being sent, it is not sent.
            tracing::error!("the outbox cannot be written: {e}");
            engine.settle(Duration::from_secs(5)).await;
            return;
        }
    }
    engine.emit(EngineEvent::OutboxChanged);
    // Whoever opens the mailbox next, on another machine too, has to know that this one may have
    // been sent. Nothing goes out before that is certain.
    match stored(engine).await {
        Some(true) => {}
        Some(false) => {
            hold(engine, &row, now_ms() + STORE_RETRY_MS, Some(NOT_STORED));
            if !waited {
                engine.emit(EngineEvent::SendFailed {
                    outbox_id: id,
                    error: NOT_STORED.into(),
                    retrying: true,
                });
            }
            return;
        }
        // It goes out when the mailbox is open again.
        None => {
            hold(engine, &row, row.send_at, row.error.as_deref());
            return;
        }
    }
    match deliver(engine, &row).await {
        Ok(()) => {
            if let Err(e) = after_sent(engine, &row, false) {
                tracing::warn!("post-send bookkeeping failed: {e}");
            }
            engine.emit(EngineEvent::OutboxChanged);
            engine.wake(row.account_id);
            // Soon known everywhere: another machine need not ask the person about it.
            let waiting = engine.clone();
            engine.spawn(async move {
                let _ = waiting.stored(STORE_PATIENCE).await;
            });
        }
        // Nobody knows whether it went out. If it did, it turns up in Sent.
        Err(Error::MaybeSent(e)) => {
            tracing::warn!(
                account_id = row.account_id,
                "the answer to a message that was sent got lost"
            );
            tracing::debug!("sending: {e}");
            let _ = engine
                .db
                .write(|tx| misc::outbox_set_state(tx, id, "checking", Some(ANSWER_LOST)));
            engine.emit(EngineEvent::OutboxChanged);
            // Look for it, once the others are on their way.
            engine.outbox_wake.notify_one();
        }
        Err(e) => {
            // The server out of reach: the message waits for another try, sooner when its account
            // reaches the server again (see `Engine::set_sync_state`).
            let retrying = e.is_transient() && row.attempts < MAX_ATTEMPTS;
            tracing::warn!(
                account_id = row.account_id,
                retrying,
                "a message was not sent"
            );
            // The server's words may name the recipients.
            tracing::debug!("sending failed: {e}");
            let error = e.to_string();
            let _ = engine.db.write(|tx| {
                if retrying {
                    let delay = 30_000 * (1 << row.attempts.min(5));
                    misc::outbox_wait(tx, id, now_ms() + delay, &error)?;
                } else {
                    misc::outbox_set_state(tx, id, "failed", Some(&error))?;
                }
                Ok(())
            });
            // A message that keeps waiting is not news again at every try.
            if !retrying || row.attempts == 0 {
                engine.emit(EngineEvent::SendFailed {
                    outbox_id: id,
                    error,
                    retrying,
                });
            }
            engine.emit(EngineEvent::OutboxChanged);
        }
    }
}

/// Whether everything written so far is stored; None when the engine closes meanwhile.
async fn stored(engine: &Engine) -> Option<bool> {
    tokio::select! {
        biased;
        _ = engine.shutdown.cancelled() => None,
        stored = engine.stored(STORE_PATIENCE) => Some(stored.is_ok()),
    }
}

/// Puts back a message that has not left.
fn hold(engine: &Engine, row: &OutboxRow, send_at: i64, why: Option<&str>) {
    let held = engine
        .db
        .write(|tx| misc::outbox_hold(tx, row.id, send_at, why));
    if let Err(e) = held {
        tracing::warn!("the outbox cannot be written: {e}");
    }
    engine.emit(EngineEvent::OutboxChanged);
}

/// Takes a sent message out of the outbox, with its draft. `filed`: its copy is in Sent already.
fn after_sent(engine: &Engine, row: &OutboxRow, filed: bool) -> Result<()> {
    let account = engine.account_row(row.account_id)?;
    let save_copy = !filed
        && account.config.save_sent_copy.unwrap_or(
            !AUTO_SAVES_SENT.contains(&account.provider.as_str())
                && account.kind == AccountKind::Imap,
        );
    let mut discarded = None;
    let mut changed = std::collections::BTreeSet::new();
    engine.db.write(|tx| {
        // It has gone out: a full mailbox has to note that, too.
        crate::db::use_reserve(tx)?;
        if save_copy {
            // The draft goes below.
            tx.execute(
                "UPDATE outbox SET state = 'sent', draft_id = NULL WHERE id = ?",
                [row.id],
            )?;
            misc::queue_op(
                tx,
                row.account_id,
                &PendingOp::AppendSent { outbox_id: row.id },
                0,
            )?;
        } else {
            misc::outbox_delete(tx, row.id)?;
        }
        // The draft is done with: its server copy goes, here and on the server.
        if let Some(draft_id) = row.draft_id {
            misc::draft_sent(tx, draft_id)?;
            if let Some((draft, threads)) = misc::draft_discard(tx, draft_id)? {
                discarded = Some(draft);
                changed = threads;
            }
        }
        let replied = row.meta.reply_to_message_id.map(|id| (id, "\\Answered"));
        let forwarded = row.meta.forward_of.map(|id| (id, "$Forwarded"));
        for (message_id, flag) in replied.into_iter().chain(forwarded) {
            let bit = if flag == "\\Answered" {
                Flags::ANSWERED
            } else {
                Flags::FORWARDED
            };
            tx.execute(
                "UPDATE messages SET flags = flags | ? WHERE id = ?",
                rusqlite::params![bit, message_id],
            )?;
            misc::queue_op(
                tx,
                row.account_id,
                &PendingOp::Flags {
                    message_ids: vec![message_id],
                    add: vec![flag.to_string()],
                    remove: vec![],
                },
                0,
            )?;
        }
        misc::record_addresses(tx, &row.meta.to, true, now_ms())?;
        Ok(())
    })?;
    if let Some(draft) = discarded {
        engine.forget_draft_files(&draft.data);
        if !changed.is_empty() {
            engine.emit(EngineEvent::MailChanged {
                account_id: draft.account_id,
                folder_ids: Vec::new(),
                thread_ids: changed.into_iter().collect(),
            });
        }
        engine.wake(draft.account_id);
    }
    Ok(())
}

#[cfg(test)]
mod once;
#[cfg(test)]
mod tests;
