//! Asking the person before something reaches other people, where their
//! client can put a question to them. It is an extra: what holds without it
//! is that the call itself names who gets what.

use std::time::Duration;

use rmcp::model::{
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction, InputRequest,
    InputRequests, InputRequiredResult, SealOptions,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::fail::{Fail, Result, told};
use crate::server::Cx;

/// How long an answer may take. Clients wait for one a minute or more.
const ANSWER_FOR: Duration = Duration::from_secs(600);
/// The question's name among the answers.
const NAME: &str = "confirm";

#[derive(Serialize, Deserialize)]
struct Asked {
    nonce: String,
    until: i64,
}

/// Goes on once the person said yes to `question`, or at once when the client
/// can't ask. An answer counts for exactly what it was asked `about` (draft,
/// version, people), for the same grant, and one time.
pub fn confirm(cx: &Cx, question: &str, about: &impl Serialize) -> Result<()> {
    if !cx.asks {
        return Ok(());
    }
    let mut question = question.to_string();
    // Clients take some 4,000 characters; what is cut says so.
    crate::text::shorten(&mut question, 3500);
    let internal = |e: String| Fail::Internal(e);
    let bound = serde_json::to_vec(&(cx.grant.id, about)).map_err(|e| internal(e.to_string()))?;
    let opened = cx
        .answer
        .state
        .as_deref()
        .and_then(|s| cx.states.open_json_with::<Asked>(s, &bound).ok());
    let Some(asked) = opened else {
        // The first round, too late an answer, or one to something else.
        let until = cx.now + ANSWER_FOR.as_millis() as i64;
        let state = cx
            .states
            .seal_json_with(
                &Asked {
                    nonce: Uuid::new_v4().to_string(),
                    until,
                },
                &SealOptions::new().associated_data(&bound).ttl(ANSWER_FOR),
            )
            .map_err(|e| internal(e.to_string()))?;
        let form = ElicitRequestParams::FormElicitationParams {
            meta: None,
            message: question,
            requested_schema: serde_json::from_value(json!({
                "type": "object",
                "properties": {},
            }))
            .map_err(|e| internal(e.to_string()))?,
        };
        let mut requests = InputRequests::new();
        requests.insert(
            NAME.into(),
            InputRequest::Elicitation(ElicitRequest::new(form)),
        );
        return Err(Fail::Ask(Box::new(InputRequiredResult::new(
            Some(requests),
            Some(state),
        ))));
    };
    let answer = cx
        .answer
        .answers
        .as_ref()
        .and_then(|a| a.get(NAME))
        .and_then(|a| ElicitResult::deserialize(a).ok());
    match answer.map(|a| a.action) {
        Some(ElicitationAction::Accept) => {
            if cx.held.first_use(&asked.nonce, asked.until, cx.now) {
                Ok(())
            } else {
                told("That confirmation was used already. Nothing was done this time.")
            }
        }
        Some(ElicitationAction::Decline) => {
            told("The person said no. Nothing went out. Ask them what they want changed.")
        }
        _ => told("The person did not answer. Nothing went out."),
    }
}
