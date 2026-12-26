//! The authorization request: what a client asks for, and what the person
//! answers on the consent page, which is part of the web app.

use std::sync::Arc;

use axum::extract::{RawQuery, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use envelope_cloud::{Error, Result, Scope, Scopes, Via};
use http::HeaderMap;
use http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::postgres::PgRow;
use url::Url;
use uuid::Uuid;

use super::clients::Client;
use super::{Params, read_scopes};
use crate::agents::{allowed, held_to};
use crate::limit::{self, Kind};
use crate::people::User;
use crate::session::{self, Person};
use crate::store::{Failed, ask};
use crate::{Accounts, Json, now, secret};

/// How long a code is good for.
const CODE: i64 = 60 * 1000;

/// A request that is as it should be.
struct Asked {
    client: Arc<Client>,
    redirect: String,
    state: Option<String>,
    challenge: String,
    scopes: Scopes,
}

/// One that is not.
enum Bad {
    /// For the person: it is not known who asks, or where answers may go.
    Shown(Error),
    /// For the client: the redirect with the error, and what it says.
    Sent(String, String),
}

impl Accounts {
    /// Checks the query of `GET /oauth/authorize`. When it is good the web
    /// app shows the consent page there; else this is the answer: a page that
    /// says what is wrong, or the way back to the client.
    pub async fn authorize(&self, query: &str) -> Result<(), Response> {
        match self.asked(query).await {
            Ok(_) => Ok(()),
            Err(Bad::Sent(redirect, why)) => {
                tracing::warn!(why, "refused an authorization request");
                Err(match To::read(&redirect) {
                    // Anybody can be a client. A link to us that goes on to
                    // another site by itself is good for one thing: to make
                    // somebody believe that the site is ours (RFC 9700, 4.11).
                    Ok(to) if to.kind == "web" => page(
                        &Error::Invalid(format!(
                            "The app asked in a way Envelope does not understand: {why}."
                        )),
                        Some((&redirect, &to.host)),
                    ),
                    // A program on this computer, which waits for its answer.
                    _ => Redirect::to(&redirect).into_response(),
                })
            }
            Err(Bad::Shown(e)) => {
                tracing::warn!(error = ?e, "refused an authorization request");
                Err(page(&e, None))
            }
        }
    }

    async fn asked(&self, query: &str) -> Result<Asked, Bad> {
        let shown = |why: &str| Bad::Shown(Error::Invalid(why.into()));
        if query.len() > 8 * 1024 {
            return Err(shown("This link is too long."));
        }
        let params = Params::read(query.as_bytes());
        // Before anything is believed: of two redirects, or two clients, one
        // would be checked and the other used.
        if params.all("client_id").nth(1).is_some() || params.all("redirect_uri").nth(1).is_some() {
            return Err(shown("This link is for more than one app."));
        }
        let id = params
            .get("client_id")
            .ok_or_else(|| shown("This link does not say which app it is for."))?;
        let client = self.client(id).await.map_err(Bad::Shown)?;
        let redirect = params
            .get("redirect_uri")
            .filter(|uri| client.may_redirect_to(uri))
            .ok_or_else(|| {
                shown("This link would send the answer to an address that is not the app's.")
            })?
            .to_owned();

        // From here on it is known where the client is.
        let state = params.get("state");
        let sent = |error: &str, why: &str| {
            let answer = [("error", error), ("error_description", why)];
            Bad::Sent(self.answer(&redirect, state, &answer), why.to_owned())
        };
        if params.has_repeated() {
            return Err(sent("invalid_request", "a parameter is there twice"));
        }
        if params.get("response_type") != Some("code") {
            return Err(sent(
                "unsupported_response_type",
                "response_type must be code",
            ));
        }
        let challenge = params
            .get("code_challenge")
            .filter(|c| secret::is_token("", c))
            .ok_or_else(|| sent("invalid_request", "code_challenge (PKCE) is needed"))?
            .to_owned();
        if params.get("code_challenge_method") != Some("S256") {
            return Err(sent(
                "invalid_request",
                "code_challenge_method must be S256",
            ));
        }
        if !self.is_for_us(&params) {
            return Err(sent(
                "invalid_target",
                &format!("resource must be {}", self.resource),
            ));
        }
        let asked = Scopes::parse(params.get("scope").unwrap_or_default());
        let scopes = if client.first_party {
            [Scope::App].into_iter().collect()
        } else {
            // `app` and names we do not know are left out. The person decides
            // on the rest, and the client is told what it got.
            match asked.intersection(Scopes::agent()) {
                scopes if scopes.is_empty() => read_scopes(),
                scopes => scopes,
            }
        };
        Ok(Asked {
            state: state.map(str::to_owned),
            client,
            redirect,
            challenge,
            scopes,
        })
    }

    /// The client's redirect with an answer, which says who gives it, so that
    /// a client of many servers cannot be made to mix them up (RFC 9207).
    fn answer(&self, redirect: &str, state: Option<&str>, answer: &[(&str, &str)]) -> String {
        let Ok(mut url) = Url::parse(redirect) else {
            return "/".into();
        };
        {
            let mut query = url.query_pairs_mut();
            query.extend_pairs(answer);
            if let Some(state) = state {
                query.append_pair("state", state);
            }
            query.append_pair("iss", &self.origin);
        }
        url.into()
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What is wrong with a link, for somebody whose browser was sent here, and
/// the way back to whoever sent it: an address and its host.
fn page(e: &Error, back: Option<(&str, &str)>) -> Response {
    let why = escaped(&e.to_string());
    let back = back.map_or_else(String::new, |(to, host)| {
        let (to, host) = (escaped(to), escaped(host));
        format!("<p><a href=\"{to}\" rel=\"noreferrer\">Go to {host}</a></p>")
    });
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta name=\"color-scheme\" content=\"light dark\"><title>Envelope</title><style>\
         body{{margin:0;min-height:100vh;display:grid;place-items:center;\
         font:16px/1.5 system-ui,sans-serif;background:light-dark(#f4f4f4,#151515);\
         color:light-dark(#1b1b1b,#ededed)}}main{{max-width:26rem;padding:2rem;text-align:center}}\
         h1{{font-size:1.25rem;font-weight:600;margin:0 0 .5rem}}\
         p{{margin:0 0 .75rem;color:light-dark(#505050,#ababab)}}a{{color:inherit}}</style>\
         </head><body><main><h1>This link does not work</h1><p>{why}</p>{back}</main></body></html>"
    );
    (
        e.status(),
        [
            (CACHE_CONTROL, "no-store"),
            (
                CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; \
                 base-uri 'none'; form-action 'none'",
            ),
        ],
        Html(html),
    )
        .into_response()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    client: About,
    redirect: To,
    scopes: Scopes,
    offered: Scopes,
    user: Option<User>,
    /// What the person let the same client do the last time. The page starts
    /// from it: a client that asks for one permission more must not get every
    /// mail account with it because the choice was made long ago.
    before: Option<Before>,
}

#[derive(Serialize)]
struct Before {
    scopes: Scopes,
    accounts: Option<Vec<i64>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct About {
    name: String,
    uri: Option<String>,
    host: Option<String>,
    first_party: bool,
}

/// Where the answer goes, for the person to see.
#[derive(Serialize)]
struct To {
    kind: &'static str,
    host: String,
}

impl To {
    fn read(redirect: &str) -> Result<To> {
        let url = Url::parse(redirect).map_err(Error::internal)?;
        let host = url.host_str().unwrap_or_default().to_owned();
        Ok(match url.scheme() {
            "https" => To { kind: "web", host },
            "http" => To {
                kind: "computer",
                host,
            },
            scheme => To {
                kind: "app",
                host: scheme.to_owned(),
            },
        })
    }
}

/// `GET /api/oauth/request`: the same query, for the consent page.
pub async fn request(
    State(accounts): State<Accounts>,
    from: limit::Client,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    accounts.limits.take(Kind::Consent, from)?;
    let asked = match accounts.asked(&query.unwrap_or_default()).await {
        Ok(asked) => asked,
        Err(Bad::Shown(e)) => return Err(e),
        // The page is not reached with such a query.
        Err(Bad::Sent(..)) => {
            return Err(Error::Invalid(
                "The app asked in a way Envelope does not understand.".into(),
            ));
        }
    };
    let client = &asked.client;
    let (user, before) = match accounts.find_who(&headers).await? {
        Some(who) if matches!(who.via, Via::Browser(_)) => {
            let (user, _) = accounts.user(who.user).await?;
            let before = if client.first_party {
                None
            } else {
                accounts.before(who.user, &client.id).await?
            };
            (Some(user), before)
        }
        _ => (None, None),
    };
    Ok(axum::Json(Request {
        redirect: To::read(&asked.redirect)?,
        scopes: asked.scopes,
        offered: if client.first_party {
            Scopes::none()
        } else {
            Scopes::agent()
        },
        client: About {
            name: client.name.clone(),
            uri: client.uri.clone(),
            host: client.host.clone(),
            first_party: client.first_party,
        },
        user,
        before,
    }))
}

impl Accounts {
    async fn before(&self, person: Uuid, client: &str) -> Result<Option<Before>> {
        let row = ask!(self.store, db => sqlx::query(
            "SELECT scopes, accounts FROM grants WHERE person = $1 AND client = $2 \
             AND kind = 'oauth' AND (expires_at IS NULL OR expires_at > $3) \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(person)
        .bind(client)
        .bind(now())
        .fetch_optional(db))?;
        let read = |row: PgRow| -> Result<Before, sqlx::Error> {
            Ok(Before {
                scopes: Scopes::parse(row.try_get("scopes")?),
                accounts: session::accounts(&row)?,
            })
        };
        Ok(row.map(read).transpose().map_err(Failed::Db)?)
    }
}

#[derive(Deserialize)]
pub struct Decision {
    /// The query of the page.
    request: String,
    allow: bool,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    accounts: Option<Vec<i64>>,
}

#[derive(Serialize)]
pub struct Decided {
    redirect: String,
}

/// `POST /api/oauth/decision`: what the person answered. The request is
/// checked again, since it comes from the page.
pub async fn decision(
    State(accounts): State<Accounts>,
    from: limit::Client,
    headers: HeaderMap,
    Person(who): Person,
    Json(decision): Json<Decision>,
) -> Result<Response> {
    accounts.limits.take(Kind::Consent, from)?;
    let query = decision.request.trim_start_matches('?');
    let asked = match accounts.asked(query).await {
        Ok(asked) => asked,
        Err(Bad::Shown(e)) => return Err(e),
        // The person has seen who asks, and where this goes.
        Err(Bad::Sent(redirect, _)) => {
            return Ok(axum::Json(Decided { redirect }).into_response());
        }
    };
    let state = asked.state.as_deref();
    let client = &asked.client;
    if decision.allow {
        // An agent stays when this session has long ended.
        if let Err(not_now) = accounts.just_signed_in(&headers).await {
            return Ok(not_now.into_response());
        }
    } else {
        tracing::info!(person = %who.user, client = %client.id, "said no to a client");
        let no = [
            ("error", "access_denied"),
            ("error_description", "the person said no"),
        ];
        let redirect = accounts.answer(&asked.redirect, state, &no);
        return Ok(axum::Json(Decided { redirect }).into_response());
    }
    let (kind, scopes, held_to) = if client.first_party {
        ("app", asked.scopes, None)
    } else {
        (
            "oauth",
            allowed(&decision.scopes)?,
            held_to(decision.accounts.as_deref())?,
        )
    };
    let code = secret::token("");
    ask!(accounts.store, db => sqlx::query(
        "INSERT INTO codes (code, person, kind, client, name, uri, redirect, challenge, resource, \
         scopes, accounts, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(secret::hash(&code))
    .bind(who.user)
    .bind(kind)
    .bind(&client.id)
    .bind(&client.name)
    .bind(&client.uri)
    .bind(&asked.redirect)
    .bind(&asked.challenge)
    .bind(&accounts.resource)
    .bind(scopes.to_string())
    .bind(&held_to)
    .bind(now() + CODE)
    .execute(db))?;
    tracing::info!(person = %who.user, client = %client.id, %scopes, "said yes to a client");
    let redirect = accounts.answer(&asked.redirect, state, &[("code", &code)]);
    Ok(axum::Json(Decided { redirect }).into_response())
}
