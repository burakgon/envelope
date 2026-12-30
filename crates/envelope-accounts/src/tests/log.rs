//! What a test writes to the log and asks the database. Every test has a thread
//! of its own, on which all it does happens.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::{self, Debug, Display, Write};
use std::sync::Once;
use std::time::Duration;

use http::HeaderMap;
use http::header::{AUTHORIZATION, COOKIE, LOCATION, SET_COOKIE};
use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

#[derive(Clone, Debug, Default)]
pub struct Statement {
    pub text: String,
    /// Until all of the answer was there.
    pub took: Duration,
}

impl Display for Statement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = self.took.as_secs_f64() * 1000.0;
        write!(f, "{ms:>7.1} ms  {:.110}", self.text)
    }
}

#[derive(Default)]
struct Kept {
    statements: Vec<Statement>,
    lines: Vec<String>,
    never: BTreeSet<String>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// Starts to keep what this test does, and only that.
pub fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tracing::subscriber::set_global_default(Listener).unwrap());
    KEPT.take();
}

pub fn statements() -> Vec<Statement> {
    KEPT.with_borrow(|kept| kept.statements.clone())
}

/// What our own code wrote to the log.
pub fn lines() -> Vec<String> {
    KEPT.with_borrow(|kept| kept.lines.clone())
}

/// The cookies, tokens, codes and addresses of a request or an answer, which
/// nobody may find in the log.
pub fn never(headers: &HeaderMap, query: &str, body: &[u8]) {
    const NAMES: [&str; 13] = [
        "access_token",
        "refresh_token",
        "token",
        "code",
        "code_verifier",
        "code_challenge",
        "state",
        "nonce",
        "invite",
        "challenge",
        "email",
        "endpoint",
        "auth",
    ];
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut form = |form: &[u8]| fields.extend(url::form_urlencoded::parse(form).into_owned());
    form(query.as_bytes());
    form(body);
    if let Some(to) = headers.get(LOCATION) {
        let to = to.to_str().unwrap();
        form(to.split_once('?').unwrap_or_default().1.as_bytes());
    }
    let mut json = vec![serde_json::from_slice(body).unwrap_or(Value::Null)];
    while let Some(value) = json.pop() {
        match value {
            Value::Array(all) => json.extend(all),
            Value::Object(all) => {
                for (name, value) in all {
                    match value {
                        Value::String(text) => fields.push((name, text)),
                        value => json.push(value),
                    }
                }
            }
            _ => {}
        }
    }
    // The way back to an agent, and what it asked for; an invitation.
    let inner: Vec<_> = fields
        .iter()
        .filter(|(name, _)| ["redirect", "request", "next", "link"].contains(&name.as_str()))
        .flat_map(|(_, value)| {
            let query = value.split_once('?').map_or(value.as_str(), |(_, q)| q);
            url::form_urlencoded::parse(query.as_bytes()).into_owned()
        })
        .collect();
    fields.extend(inner);
    let named = fields
        .into_iter()
        .filter(|(name, _)| NAMES.contains(&name.as_str()))
        .map(|(_, value)| value);
    let cookies = headers
        .get_all(COOKIE)
        .iter()
        .chain(headers.get_all(SET_COOKIE))
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .filter_map(|cookie| Some(cookie.split_once('=')?.1.to_owned()));
    let bearer = headers.get(AUTHORIZATION);
    let bearer = bearer.and_then(|value| Some(value.to_str().ok()?.split_once(' ')?.1.to_owned()));
    let all = named.chain(cookies).chain(bearer);
    // "Lax" and the like are no secrets.
    let all: Vec<String> = all.filter(|secret| secret.len() > 9).collect();
    KEPT.with_borrow_mut(|kept| kept.never.extend(all));
}

pub fn check() {
    KEPT.with_borrow(|kept| {
        for line in &kept.lines {
            assert!(!line.contains('@'), "an address in the log: {line}");
            for secret in &kept.never {
                assert!(!line.contains(secret), "{secret} in the log: {line}");
            }
        }
    });
}

struct Listener;

impl Subscriber for Listener {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // Not only events: sqlx asks first whether anybody listens.
        !metadata.is_span()
            && (metadata.target() == "sqlx::query"
                || metadata.target().starts_with("envelope_accounts"))
    }

    fn event(&self, event: &Event<'_>) {
        if event.metadata().target() == "sqlx::query" {
            let mut statement = Statement::default();
            event.record(&mut statement);
            KEPT.with_borrow_mut(|kept| kept.statements.push(statement));
        } else {
            let mut line = Line(event.metadata().level().to_string());
            event.record(&mut line);
            if super::dsql::on_dsql() {
                eprintln!("{}", line.0);
            }
            KEPT.with_borrow_mut(|kept| kept.lines.push(line.0));
        }
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

impl Visit for Statement {
    fn record_debug(&mut self, _: &Field, _: &dyn Debug) {}

    fn record_str(&mut self, field: &Field, value: &str) {
        // The whole of it is only given when the summary is not.
        match field.name() {
            "summary" => self.text = value.to_owned(),
            "db.statement" if !value.is_empty() => {
                self.text = value.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            _ => {}
        }
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        if field.name() == "elapsed_secs" {
            self.took = Duration::from_secs_f64(value);
        }
    }
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        write!(self.0, " {}={value:?}", field.name()).unwrap();
    }
}
