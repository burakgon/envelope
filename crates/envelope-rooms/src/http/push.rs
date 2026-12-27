//! `/api/push`: which browsers get notifications.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::response::Response;
use envelope_cloud::{Error, PushTarget};
use http::StatusCode;
use serde::Deserialize;
use serde_json::json;

use super::answer::{self, With};
use super::{Caller, Refused, body};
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
    let key = inner.pusher.as_ref().map(|p| &p.public);
    answer::json(&json!({ "key": key }), with)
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
