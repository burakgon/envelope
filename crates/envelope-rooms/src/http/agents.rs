//! `GET /api/agents/log`: what agents did in the mailbox.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;

use super::answer::{self, With};
use super::{Asked, Caller, Refused};
use crate::rooms::Inner;

#[derive(Deserialize)]
pub(super) struct Which {
    agent: Option<String>,
    limit: Option<i64>,
}

pub(super) async fn log(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    Asked(which): Asked<Which>,
) -> Result<Response, Refused> {
    let room = inner.enter(caller.who.user).await?;
    let engine = room.engine.clone();
    let agent = which.agent.filter(|a| !a.is_empty());
    let limit = which.limit.unwrap_or(100);
    let log = move || Ok(engine.agent_log(agent.as_deref(), limit)?);
    let entries = caller.person.limits.on_a_thread(log).await?;
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    answer::json(&entries, with)
}
