//! `/api/push`: which browsers and phones get notifications, and what the
//! buttons of these do.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::response::Response;
use envelope_cloud::{Error, PushTarget};
use http::{HeaderMap, StatusCode, header};
use serde::Deserialize;
use serde_json::json;

use super::answer::{self, With};
use super::{Caller, Refused, body, call};
use crate::limits::{PUSH_TARGETS, SMALL_BODY};
use crate::rooms::Inner;

/// `GET /api/push/key`
pub(super) async fn key(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
) -> Result<Response, Refused> {
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    let pusher = inner.pusher.as_ref();
    let key = pusher.map(|p| &p.public);
    let apple = pusher.is_some_and(|p| p.reaches_apple());
    answer::json(&json!({ "key": key, "apple": apple }), with)
}

/// `PushSubscription.toJSON()`
#[derive(Deserialize)]
pub(super) struct Subscription {
    endpoint: String,
    keys: Keys,
}

#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

/// `POST /api/push`
pub(super) async fn add(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    body: Body,
) -> Result<StatusCode, Refused> {
    let Some(pusher) = &inner.pusher else {
        return Err(Error::NotFound("This server sends no notifications.".into()).into());
    };
    let subscription: Subscription = body::json(&inner, &caller.person, body, SMALL_BODY).await?;
    let target = PushTarget {
        endpoint: subscription.endpoint,
        p256dh: subscription.keys.p256dh,
        auth: subscription.keys.auth,
        app: None,
    };
    pusher.check(&target)?;
    let known = inner.directory.push_targets(caller.who.user).await?;
    if known.len() >= PUSH_TARGETS && !known.iter().any(|t| t.endpoint == target.endpoint) {
        return Err(Error::Invalid(
            "Too many browsers get notifications. Turn them off somewhere first.".into(),
        )
        .into());
    }
    inner.directory.add_push_target(&caller.who, target).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(super) struct Endpoint {
    endpoint: String,
}

/// `DELETE /api/push`
pub(super) async fn remove(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    body: Body,
) -> Result<StatusCode, Refused> {
    let Endpoint { endpoint } = body::json(&inner, &caller.person, body, SMALL_BODY).await?;
    inner
        .directory
        .remove_push_target(caller.who.user, &endpoint)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/push/act/{button}`: a button of a notification, pressed where
/// nobody is signed in at that moment. The slip that came with it says who may
/// do what (slip.rs), and is asked for before anything else.
pub(super) async fn act(
    State(inner): State<Arc<Inner>>,
    Path(button): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, Refused> {
    let slip = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok()?.strip_prefix("Slip "));
    let now = envelope_core::db::now_ms();
    let (Some(pusher), Some(slip)) = (&inner.pusher, slip) else {
        return Err(Error::SignedOut.into());
    };
    let slip = pusher.pen.read(slip, now).ok_or(Error::SignedOut)?;
    let (command, args) = slip
        .command(&button)
        .ok_or_else(|| Error::Invalid("This notification has no such button.".into()))?;
    let targets = inner.directory.push_targets(slip.user).await?;
    if !slip.went_to(&targets) {
        return Err(Error::SignedOut.into());
    }
    call::by_a_button(inner, slip.user, command, &args).await?;
    Ok(StatusCode::NO_CONTENT)
}
