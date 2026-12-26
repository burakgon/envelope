//! The requests that take more than one of the crates to answer: deleting an
//! Envelope account, the page where a person lets an agent in, and taking its
//! access away again.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::middleware::from_fn;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};
use envelope_accounts::{Accounts, NotNow, SameOrigin, to_the_end};
use envelope_cloud::{Error, Mailboxes};
use http::{HeaderMap, StatusCode};
use serde::Deserialize;
use tokio::sync::oneshot;
use tokio_util::task::TaskTracker;
use url::Url;
use uuid::Uuid;

use crate::web::Web;

#[derive(Clone)]
struct Parts {
    accounts: Accounts,
    mailboxes: Arc<dyn Mailboxes>,
    web: Web,
    leaving: TaskTracker,
}

/// `leaving` holds the deletions under way. They go on without the request
/// that asked for them, so whoever stops the server has to wait for them.
pub fn router(
    accounts: Accounts,
    mailboxes: Arc<dyn Mailboxes>,
    web: Web,
    public_url: &Url,
    leaving: TaskTracker,
) -> Router {
    Router::new()
        .route("/api/account", delete(remove))
        .route("/api/agents/{id}", delete(remove_agent))
        .route("/oauth/authorize", get(consent))
        .layer(SameOrigin::new(public_url))
        .layer(from_fn(to_the_end))
        .with_state(Parts {
            accounts,
            mailboxes,
            web,
            leaving,
        })
}

/// Shows the web app, which asks the person, once the request is known to be
/// a good one; else says what is wrong with it, or sends that back to whoever
/// asked.
async fn consent(
    State(parts): State<Parts>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    // An agent may describe itself on its own server, which is then asked:
    // not as often as somebody likes.
    let peer = peer.map(|Extension(ConnectInfo(address))| address.ip());
    if let Err(error) = parts.accounts.may_ask(&headers, peer) {
        return error.into_response();
    }
    match parts.accounts.authorize(&query.unwrap_or_default()).await {
        Ok(()) => parts.web.page(&headers),
        Err(answer) => answer,
    }
}

/// Takes an agent's access away, and then what it left to be sent later: in
/// this order, or it could leave more in between.
async fn remove_agent(
    State(parts): State<Parts>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Response, Error> {
    let who = parts.accounts.remove_agent(&headers, id).await?;
    match stop_mail(&*parts.mailboxes, who.user, id).await {
        Ok(()) => {
            parts.accounts.stopped(id).await;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        // It is tried again, but maybe too late. And the agent is off the list
        // by now, so the person cannot ask for it again.
        Err(_) => {
            parts.accounts.stop_soon();
            let body = serde_json::json!({
                "message": "The agent has no access any more, but mail it left in your outbox \
                            could not be stopped. Look at the outbox.",
                "kind": "error",
            });
            Ok((StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response())
        }
    }
}

/// Stops the mail of agents whose access ends in any other way, and of those
/// above that a crash or a failure left. Can be stopped at any moment.
pub async fn stop_ended(accounts: Accounts, mailboxes: Arc<dyn Mailboxes>) {
    let stop = |user, agent| {
        let mailboxes = mailboxes.clone();
        async move { stop_mail(&*mailboxes, user, agent).await }
    };
    accounts.stop_ended(stop).await;
}

/// Stops what an agent that has no access any more left in the outbox.
async fn stop_mail(mailboxes: &dyn Mailboxes, user: Uuid, agent: Uuid) -> Result<(), Error> {
    let stop = async || {
        let mailbox = mailboxes.open(user).await?;
        let stopped = envelope_mcp::stop_all_of(&mailbox, agent).await?;
        if stopped > 0 {
            mailboxes.touched(user);
            tracing::info!(%user, %agent, stopped, "stopped an agent's mail");
        }
        Ok(())
    };
    // One that was on its way at the first time may be there at the second.
    let Err(error) = stop().await else {
        return Ok(());
    };
    tracing::warn!(%user, %agent, ?error, "an agent's mail is not stopped yet");
    stop().await.inspect_err(|error| {
        tracing::warn!(%user, %agent, ?error, "an agent's mail may still go out");
    })
}

#[derive(Deserialize)]
struct Remove {
    /// `delete`, typed by the person.
    confirm: String,
}

async fn remove(
    State(parts): State<Parts>,
    headers: HeaderMap,
    Json(body): Json<Remove>,
) -> Result<Response, NotNow> {
    // Only from the app in a browser, where the person has just typed it, and
    // has signed in a moment ago: not somebody at a computer left open.
    let who = parts.accounts.just_signed_in(&headers).await?;
    if body.confirm != "delete" {
        return Err(Error::Invalid("Type \"delete\" to confirm.".into()).into());
    }
    let accounts = parts.accounts.clone();
    // In a task of its own: the request ends when the page is closed or loses
    // its connection, and nobody must be gone while their mailbox goes on.
    let (tell, told) = oneshot::channel();
    let work = parts.leaving.clone().spawn(async move {
        // This is the deletion: from here on nobody is this person any more,
        // and the key of the mailbox is gone, without which nobody can read it.
        let left = parts.accounts.leave(who.user).await;
        let gone = left.is_ok();
        if let Err(error) = &left {
            tracing::warn!(user = %who.user, ?error, "the account is not deleted");
        }
        // Whoever closed the page does not hear it.
        let _ = tell.send(left);
        // What goes wrong from here on is no concern of the person any more,
        // and tried again (`finish_leaving`).
        if gone {
            clean_up(&parts.accounts, &*parts.mailboxes, who.user).await;
        }
    });
    told.await.map_err(Error::internal)??;
    let _ = tokio::time::timeout(CLEANING, work).await;
    Ok(accounts.signed_out())
}

/// How long the answer waits for the cleaning up.
const CLEANING: Duration = Duration::from_secs(10);

/// How often to look for people whose deletion is not finished, among them all
/// that `envelope-server remove` deletes, and how soon again after something
/// went wrong.
const FINISH_EVERY: Duration = Duration::from_secs(5 * 60);
const FINISH_AGAIN: Duration = Duration::from_secs(60);

/// Finishes what a crash or a failure left of people who are gone, and what
/// `envelope-server remove` began: when the server starts, and every few
/// minutes. Can be stopped at any moment.
pub async fn finish_leaving(accounts: Accounts, mailboxes: Arc<dyn Mailboxes>) {
    let mut again = FINISH_AGAIN;
    loop {
        let mut all = true;
        match accounts.leaving().await {
            Ok(people) => {
                for user in people {
                    all &= clean_up(&accounts, &*mailboxes, user).await;
                }
            }
            Err(error) => {
                tracing::warn!(?error, "cannot see who is leaving");
                all = false;
            }
        }
        if all {
            again = FINISH_AGAIN;
            tokio::time::sleep(FINISH_EVERY).await;
        } else {
            tokio::time::sleep(again).await;
            again = FINISH_EVERY.min(again * 2);
        }
    }
}

/// Whether nothing is left. Every step can be repeated, also by two at the
/// same time.
async fn clean_up(accounts: &Accounts, mailboxes: &dyn Mailboxes, user: Uuid) -> bool {
    let done = async {
        mailboxes.erase(user).await?;
        accounts.delete(user).await
    };
    let done = done.await;
    match &done {
        Ok(()) => tracing::info!(%user, "account deleted"),
        Err(error) => tracing::warn!(%user, ?error, "something is left of a deleted account"),
    }
    done.is_ok()
}
