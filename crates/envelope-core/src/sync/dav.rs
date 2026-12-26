//! The servers of an account's calendars, contacts and tasks (CalDAV and
//! CardDAV): who Envelope signs in as there, where they keep things, and what
//! comes of it when they refuse.

use envelope_dav::{Auth, DavClient, DavError, ServiceType};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::AccountTokens;
use crate::db::contacts::set_account_state_value;
use crate::db::mail::{self, AccountRow};
use crate::db::{calendar, contacts, now_ms, tasks};
use crate::engine::{Engine, explain_setup_error};
use crate::error::{Error, Result};
use crate::model::{AccountConfig, AccountKind, AuthMethod, EngineEvent};
use crate::tasks::TaskListKind;
use crate::{providers, secrets};

/// How long a server that refuses is left alone: as long as it has refused by
/// then, within these bounds, so it is asked less and less often. Asked every
/// few minutes it would lock the person out, or this computer with everybody
/// on it.
const SHORTEST: i64 = 15 * 60 * 1000;
const LONGEST: i64 = 6 * 60 * 60 * 1000;

/// Since when an account signs in the way it does, in its state. What comes of
/// a round that began before is about the servers or passwords it had then.
const SINCE: &str = "davSince";

/// Which of an account's servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dav {
    /// With the tasks.
    Calendars,
    Contacts,
}

/// A refusal, as an account's state has it.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Refusal {
    /// When the server began to refuse,
    since: i64,
    /// and when it was asked last.
    asked: i64,
}

impl Dav {
    const BOTH: [Dav; 2] = [Dav::Calendars, Dav::Contacts];

    fn service(self) -> ServiceType {
        match self {
            Dav::Calendars => ServiceType::CalDav,
            Dav::Contacts => ServiceType::CardDav,
        }
    }

    /// Where the account's state has what is known of it: the place where
    /// things are kept, the address this was found from, and a [`Refusal`].
    fn keys(self) -> [&'static str; 3] {
        match self {
            Dav::Calendars => ["caldavHome", "caldavUrl", "caldavRefused"],
            Dav::Contacts => ["carddavHome", "carddavUrl", "carddavRefused"],
        }
    }

    /// Its address, for an account that signs in there with a password.
    fn address(self, account: &AccountRow) -> Option<&str> {
        let config = &account.config;
        let url = match self {
            Dav::Calendars => &config.caldav_url,
            Dav::Contacts => &config.carddav_url,
        };
        url.as_deref().filter(|_| signs_in(account))
    }

    /// Whether anything of the account was ever found there.
    fn is_known(self, account: &AccountRow) -> bool {
        account
            .state
            .get(self.keys()[0])
            .is_some_and(Value::is_string)
    }

    fn refusal(self, account: &AccountRow) -> Option<Refusal> {
        self.address(account)?;
        Refusal::deserialize(account.state.get(self.keys()[2])?).ok()
    }
}

/// Whether it is an account that signs in to such servers with a password.
fn signs_in(account: &AccountRow) -> bool {
    matches!(account.kind, AccountKind::Imap | AccountKind::Gmail)
        && account.config.auth == AuthMethod::Password
}

pub(crate) fn dav_err(e: DavError) -> Error {
    if e.is_transient() {
        Error::Network(e.to_string())
    } else if matches!(e, DavError::Unauthorized | DavError::TokenSource(_)) {
        Error::Auth(e.to_string())
    } else {
        Error::Other(e.to_string())
    }
}

fn build(url: &str, auth: Auth, config: &AccountConfig) -> Result<DavClient> {
    DavClient::builder(url)
        .auth(auth)
        .accept_invalid_certs(config.accept_invalid_certs)
        .build()
        .map_err(dav_err)
}

/// A client for one of the account's servers, signed in as the person said:
/// with a user name and password of its own, or with those of the mail.
pub(crate) async fn client(engine: &Engine, account: &AccountRow, url: &str) -> Result<DavClient> {
    let config = &account.config;
    let auth = match config.auth {
        AuthMethod::Password => {
            let (user, password) = match config.dav_username.as_deref() {
                Some(user) => (user, secrets::dav_password_key(account.id)),
                None => {
                    let user = config.imap.as_ref().map(|imap| imap.username.as_str());
                    let user = user.filter(|user| !user.is_empty());
                    let user = user.unwrap_or(&account.email);
                    (user, secrets::password_key(account.id))
                }
            };
            let password = engine.secrets.get(&password).await?;
            let password = password.ok_or_else(|| Error::Auth("password missing".into()))?;
            Auth::basic(user, password)
        }
        _ => Auth::Bearer(AccountTokens::new(engine, account.id)),
    };
    build(url, auth, config)
}

/// Where the account's calendars or contacts are on the server at `url`. It
/// is asked once, and again when the address or the sign-in changes.
pub(crate) async fn home(
    engine: &Engine,
    account: &AccountRow,
    client: &DavClient,
    server: Dav,
    url: &str,
) -> Result<String> {
    let [home, from, _] = server.keys();
    // As it is by now: calendars and tasks find it for each other.
    let state = engine.account_row(account.id)?.state;
    let known = |key: &str| state.get(key).and_then(Value::as_str);
    if let Some(home) = known(home).filter(|_| known(from).is_none_or(|from| from == url)) {
        return Ok(home.to_owned());
    }
    let found = client.discover_from(url, server.service()).await;
    let found = found.map_err(dav_err)?;
    let (set, nothing) = match server {
        Dav::Calendars => (&found.calendar_home_set, "the server has no calendars"),
        Dav::Contacts => (
            &found.addressbook_home_set,
            "the server has no address books",
        ),
    };
    let place = set.first().ok_or_else(|| Error::Other(nothing.into()))?;
    engine.db.write(|tx| {
        is_as_before(tx, account)?;
        set_account_state_value(tx, account.id, home, &json!(place))?;
        set_account_state_value(tx, account.id, from, &json!(url))
    })?;
    Ok(place.clone())
}

/// Makes sure that the account still signs in as it did when it was read:
/// what a round brings from the servers it had then is not kept.
pub(crate) fn is_as_before(tx: &Transaction<'_>, account: &AccountRow) -> Result<()> {
    let now = mail::get_account(tx, account.id)?;
    if now.state.get(SINCE) == account.state.get(SINCE) {
        return Ok(());
    }
    Err(Error::Network("the sign-in changed meanwhile".into()))
}

// ---------------------------------------------------------------------------
// Refusals

/// Whether the server refuses the sign-in, and is not to be asked for now.
pub(crate) fn is_left_alone(account: &AccountRow, server: Dav) -> bool {
    server.refusal(account).is_some_and(|refusal| {
        let wait = (refusal.asked - refusal.since).clamp(SHORTEST, LONGEST);
        (0..wait).contains(&(now_ms() - refusal.asked))
    })
}

/// Whether the person has to sign in again, to one of the two. Where it went
/// well before, only when it is refused for the second time: some servers
/// (iCloud's, Yahoo's) do it now and then, and take it a little later.
pub(crate) fn is_refused(account: &AccountRow) -> bool {
    let refuses = |server: Dav| {
        let refusal = server.refusal(account);
        refusal.is_some_and(|r| r.asked > r.since || !server.is_known(account))
    };
    offered(account).is_none() && Dav::BOTH.into_iter().any(refuses)
}

/// What came of a round with a server. The interface asks for the sign-in
/// while it is refused.
pub(crate) fn note<T>(engine: &Engine, account: &AccountRow, server: Dav, round: &Result<T>) {
    let refused = match round {
        Ok(_) => false,
        Err(e) if e.is_auth() => true,
        // That says nothing about the sign-in.
        Err(_) => return,
    };
    let before = server.refusal(account);
    if server.address(account).is_none() || (!refused && before.is_none()) {
        return;
    }
    let account_id = account.id;
    let asked = now_ms();
    let since = before.map_or(asked, |before| before.since);
    let refusal = refused.then_some(Refusal { since, asked });
    let noted = engine.db.write(|tx| {
        is_as_before(tx, account)?;
        set_account_state_value(tx, account_id, server.keys()[2], &json!(refusal))
    });
    if let Err(e) = noted {
        tracing::debug!(account_id, "not noted: {e}");
        return;
    }
    if refused != before.is_some() {
        let what = ["takes the sign-in again", "refuses the sign-in"][usize::from(refused)];
        tracing::info!(account_id, ?server, "the server {what}");
    }
    let now = engine.account_row(account_id);
    let shown = |account: &AccountRow| (is_refused(account), offered(account).is_some());
    if now.is_ok_and(|now| shown(&now) != shown(account)) {
        engine.emit(EngineEvent::AccountsChanged);
    }
}

/// The account signs in anew: with another password, for one.
pub(crate) fn start_over(tx: &Transaction<'_>, account_id: i64) -> Result<()> {
    for server in Dav::BOTH {
        set_account_state_value(tx, account_id, server.keys()[2], &Value::Null)?;
    }
    set_account_state_value(tx, account_id, SINCE, &json!(now_ms()))
}

// ---------------------------------------------------------------------------
// Settings

/// Where the account's calendars and contacts are, when they want a sign-in of
/// their own that nobody has given yet: at a provider that is known for it, or
/// on a server that never took the one of the mail.
pub(crate) fn offered(account: &AccountRow) -> Option<&str> {
    let has_one = account.config.dav_username.is_some();
    if !signs_in(account) || has_one || Dav::BOTH.iter().any(|dav| dav.is_known(account)) {
        return None;
    }
    let refuses = |server: &Dav| server.refusal(account).is_some();
    let refusing = || Dav::BOTH.into_iter().find(refuses)?.address(account);
    at_provider(account).or_else(refusing)
}

fn at_provider(account: &AccountRow) -> Option<&'static str> {
    providers::dav_sign_in(&account.provider, account.config.imap.as_ref())
}

/// A user name without a server is none.
pub(crate) fn tidy(config: &mut AccountConfig) {
    let nowhere = config.caldav_url.is_none() && config.carddav_url.is_none();
    let user = config.dav_username.take();
    let user = user.map(|user| user.trim().to_owned());
    config.dav_username = user.filter(|user| !nowhere && !user.is_empty());
}

/// Whether calendars and contacts are signed in to in the same way with both.
pub(crate) fn same(a: &AccountConfig, b: &AccountConfig) -> bool {
    a.caldav_url == b.caldav_url
        && a.carddav_url == b.carddav_url
        && a.dav_username == b.dav_username
}

/// Whether both are the same but for calendars and contacts.
pub(crate) fn same_mail(a: &AccountConfig, b: &AccountConfig) -> bool {
    let mut a = a.clone();
    a.caldav_url.clone_from(&b.caldav_url);
    a.carddav_url.clone_from(&b.carddav_url);
    a.dav_username.clone_from(&b.dav_username);
    a == *b
}

/// Signs in to the account's calendars and contacts, and gives the settings it
/// has with that.
pub(crate) async fn sign_in(
    account: &AccountRow,
    username: &str,
    password: &str,
) -> Result<AccountConfig> {
    let mut config = with_sign_in(account, username)?;
    try_sign_in(&config, password).await?;
    // An address that was found by itself is that of the calendars. Many
    // servers have the contacts there as well.
    if let Some(url) = &config.caldav_url
        && config.carddav_url.is_none()
        && offered(account).is_some()
    {
        let user = config.dav_username.as_deref().unwrap_or_default();
        let client = build(url, Auth::basic(user, password), &config)?;
        if (client.discover_from(url, ServiceType::CardDav).await).is_ok() {
            config.carddav_url = Some(url.clone());
        }
    }
    Ok(config)
}

/// The account's settings with `username` at its calendars and contacts. What
/// was guessed when it was added counts for nothing at a provider that is
/// known, as long as nothing was found there.
fn with_sign_in(account: &AccountRow, username: &str) -> Result<AccountConfig> {
    let mut config = account.config.clone();
    if let Some(url) = at_provider(account).filter(|_| offered(account).is_some()) {
        config.caldav_url = Some(url.into());
        config.carddav_url = Some(url.into());
    }
    config.dav_username = Some(username.into());
    tidy(&mut config);
    if !signs_in(account) || config.dav_username.is_none() {
        return Err(Error::Invalid(
            "The calendars and contacts of this account have no sign-in of their own.".into(),
        ));
    }
    Ok(config)
}

/// Whether the servers in these settings let the person in with the user name
/// and password for calendars and contacts.
pub(crate) async fn try_sign_in(config: &AccountConfig, password: &str) -> Result<()> {
    let user = config.dav_username.as_deref().unwrap_or_default();
    if user.is_empty() || password.is_empty() {
        return Err(Error::CalendarAuth(
            "Enter the user name and password of the calendars and contacts.".into(),
        ));
    }
    let calendars = config.caldav_url.as_deref();
    // One server for both is asked once.
    let contacts = config.carddav_url.as_deref();
    let contacts = contacts.filter(|url| calendars != Some(*url));
    for (server, url) in [(Dav::Calendars, calendars), (Dav::Contacts, contacts)] {
        let Some(url) = url else { continue };
        let client = build(url, Auth::basic(user, password), config)?;
        let found = client.discover_from(url, server.service()).await;
        found.map_err(|e| explain(url, dav_err(e)))?;
    }
    Ok(())
}

/// Says what is wrong with a sign-in that somebody has just typed.
fn explain(url: &str, e: Error) -> Error {
    let address = url::Url::parse(url).ok();
    let host = address.as_ref().and_then(|url| url.host_str());
    let host = host.unwrap_or(url);
    if e.is_auth() {
        return Error::CalendarAuth(format!("{host} refused this user name and password."));
    }
    let port = address.as_ref().and_then(url::Url::port_or_known_default);
    explain_setup_error("calendar", host, port.unwrap_or(443), e)
}

/// The account's calendars and contacts are elsewhere from now on, somebody
/// else's, or nowhere: what is known of the server goes, and what came from an
/// address that is no more.
pub(crate) fn moved(tx: &Transaction<'_>, account_id: i64, config: &AccountConfig) -> Result<()> {
    let known = Dav::BOTH.into_iter().flat_map(|server| server.keys());
    for key in known.chain(["carddavBookCreated"]) {
        set_account_state_value(tx, account_id, key, &Value::Null)?;
    }
    if config.caldav_url.is_none() {
        calendar::sync_calendars(tx, account_id, "caldav", &[])?;
        tasks::sync_lists(tx, account_id, TaskListKind::Caldav, &[])?;
    }
    if config.carddav_url.is_none() {
        contacts::sync_books(tx, account_id, "carddav", &[])?;
    }
    start_over(tx, account_id)
}

#[cfg(test)]
mod tests;
