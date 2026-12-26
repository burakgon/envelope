//! `POST /api/ai/run`: an AI task, its words as they are written. The task
//! runs only as far as somebody reads it, and not at all once they are gone.

use std::sync::Arc;
use std::task::Poll;

use axum::body::Body;
use axum::extract::State;
use axum::response::Response;
use bytes::Bytes;
use envelope_api::CallError;
use envelope_core::ai::{AiEvent, AiTask};
use futures::stream;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use super::answer::{self, LINES, With};
use super::call::or_closing;
use super::{Caller, Refused, body};
use crate::limits::BODY;
use crate::rooms::Inner;

#[derive(Deserialize)]
pub(super) struct Run {
    task: AiTask,
}

/// `{"event":…}`, `{"ok":…}` or `{"err":…}`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Line {
    Event(AiEvent),
    Ok(String),
    Err(CallError),
}

impl Line {
    fn write(&self) -> Bytes {
        let mut line = serde_json::to_vec(self).unwrap_or_default();
        line.push(b'\n');
        line.into()
    }
}

pub(super) async fn run(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    body: Body,
) -> Result<Response, Refused> {
    let permit = caller.person.limits.ai()?;
    let Run { task } = body::json(&inner, &caller.person, body, BODY).await?;
    let room = inner.enter(caller.who.user).await?;
    let alive = inner.timing.alive;
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    let (say, mut said) = mpsc::unbounded_channel::<AiEvent>();
    let mut run = Box::pin(async move {
        let _held = permit;
        let on_event = Box::new(move |event| {
            let _ = say.send(event);
        });
        let run = inner.commands.ai_run(&room.engine, task, on_event);
        let done = room.engine.own(run).await;
        or_closing(&room, done)
    });
    let mut result = None;
    let mut over = false;
    let lines = stream::poll_fn(move |cx| {
        if over {
            return Poll::Ready(None);
        }
        // What it says while it is polled is in the channel then.
        if result.is_none()
            && let Poll::Ready(done) = run.as_mut().poll(cx)
        {
            result = Some(done);
        }
        if let Poll::Ready(Some(event)) = said.poll_recv(cx) {
            return Poll::Ready(Some(Line::Event(event).write()));
        }
        let Some(done) = result.take() else {
            return Poll::Pending;
        };
        over = true;
        Poll::Ready(Some(done.map_or_else(Line::Err, Line::Ok).write()))
    });
    Ok(answer::streamed(
        LINES,
        answer::alive(lines, b" ", alive),
        with,
    ))
}
