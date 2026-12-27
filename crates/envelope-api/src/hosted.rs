//! What a server does not do for the people whose mailboxes it keeps. The
//! interface does not offer it there either, but whoever is signed in can ask
//! for any command by its name, with any arguments. The server is everybody's:
//! what one person asks for must not take it from the others.
//!
//! Files are the business of [`crate::files`], and what the app itself does on
//! a computer (its windows, its place in the tray, updates) is no command.

use std::collections::HashSet;
use std::hash::Hash;
use std::net::IpAddr;

use envelope_core::Engine;
use envelope_core::ai::{AiPresetView, AiSettings};
use envelope_core::model::{AccountConfig, Security};
use envelope_net::Reach;
use url::{Host, Url};

use crate::CallError;

/// Mail accounts in a mailbox. Each holds connections for as long as it is there.
const ACCOUNTS: usize = 30;
/// Calendars subscribed to by their address, each fetched again and again.
const SUBSCRIPTIONS: usize = 50;

/// How many of these one call may name (see [`few`]). The interface sends
/// fewer: what one message has, whom it goes to, a page of contacts.
pub(crate) const ATTACHMENTS: usize = 1_000;
pub(crate) const PEOPLE: usize = 500;
pub(crate) const CONTACTS: usize = 5_000;
pub(crate) const IMPORTED: usize = 10_000;

/// Arguments larger than this have pictures in them: a draft, a signature, a
/// template.
const LARGE: usize = 1024 * 1024;
/// More values than any of those has.
const VALUES: usize = 200_000;
/// The longest text of all other commands, as it is written in JSON: a name,
/// an address, a comment. A list of a thousand is still one answer then.
const TEXT: usize = 64 * 1024;

/// Refuses arguments that are too much, before they are read. Texts come back
/// in lists, again and again, a thousand of them at once. And many small
/// values take far more room than their JSON: an empty address in a draft has
/// 13 bytes there and takes 48.
pub(crate) fn check_args(engine: &Engine, command: &str, args: &str) -> Result<(), CallError> {
    if !engine.is_hosted() || args.len() <= TEXT {
        return Ok(());
    }
    let (values, longest) = measure(args);
    if longest > longest_text(command) {
        return Err(CallError::invalid("This text is too long."));
    }
    if args.len() > LARGE && values > VALUES {
        return Err(CallError::invalid("This is too much at once."));
    }
    Ok(())
}

/// How long a text in the arguments of a command may be.
fn longest_text(command: &str) -> usize {
    match command {
        // With pictures in it: a signature, a template. What is kept of them
        // has limits of its own.
        "save_draft" | "send" | "identity_save" | "contact_save" | "settings_set" => usize::MAX,
        // A page, or many: notes, a key.
        "auto_reply_set" | "crypto_import_text" | "event_create" | "event_update"
        | "task_create" | "task_update" => LARGE,
        _ => TEXT,
    }
}

/// How many values a JSON text has, and how long the longest text in it is,
/// in bytes and as it is written. Values in objects count without their
/// names: a comma, or the bracket around it, comes before each but the first.
/// (Empty brackets count for one too many.)
fn measure(json: &str) -> (usize, usize) {
    let (mut values, mut longest) = (1, 0);
    // Where the text begins that is being read.
    let mut text = None;
    let mut bytes = json.bytes().enumerate();
    while let Some((at, b)) = bytes.next() {
        match b {
            // Whatever comes next, it does not end the text.
            b'\\' if text.is_some() => _ = bytes.next(),
            b'"' => match text.take() {
                Some(start) => longest = longest.max(at - start),
                None => text = Some(at + 1),
            },
            b',' | b'[' | b'{' if text.is_none() => values += 1,
            _ => {}
        }
    }
    (values, longest)
}

/// What a command goes through one by one, and answers, fetches or asks
/// somebody about each. On a server each comes once, however often it was
/// sent, and only so many at a time.
pub(crate) fn few<T: Clone + Eq + Hash>(
    engine: &Engine,
    list: Vec<T>,
    most: usize,
) -> Result<Vec<T>, CallError> {
    if !engine.is_hosted() {
        return Ok(list);
    }
    let mut seen = HashSet::new();
    let list: Vec<T> = list
        .into_iter()
        .filter(|item| seen.insert(item.clone()))
        .collect();
    if list.len() > most {
        return Err(CallError::invalid(format!(
            "Envelope Cloud does this for up to {most} at a time."
        )));
    }
    Ok(list)
}

/// Refuses one more mail account in a mailbox that has as many as a server
/// keeps connected. With `email`, when it is known: signing in again to an
/// account that is there is always possible.
pub fn check_new_account(engine: &Engine, email: Option<&str>) -> Result<(), CallError> {
    if !engine.is_hosted() {
        return Ok(());
    }
    let accounts = engine.accounts()?;
    let there = |email: &str| {
        accounts
            .iter()
            .any(|a| a.email.eq_ignore_ascii_case(email.trim()))
    };
    if accounts.len() >= ACCOUNTS && !email.is_some_and(there) {
        return Err(CallError::invalid(format!(
            "Envelope Cloud keeps up to {ACCOUNTS} mail accounts in a mailbox."
        )));
    }
    Ok(())
}

/// The same for calendars subscribed to.
pub(crate) fn check_new_subscription(engine: &Engine) -> Result<(), CallError> {
    if engine.is_hosted() {
        let calendars = engine.calendars()?;
        let subscribed = calendars.iter().filter(|c| c.kind == "subscription");
        if subscribed.count() >= SUBSCRIPTIONS {
            return Err(CallError::invalid(format!(
                "Envelope Cloud subscribes to up to {SUBSCRIPTIONS} calendars in a mailbox."
            )));
        }
    }
    Ok(())
}

/// Whether what this mailbox connects to is out on the internet. It is on a
/// server for everybody. Whoever runs one at home for themselves lets it reach
/// their own network (`ENVELOPE_REACH_ANYWHERE`) and what runs there.
fn on_a_public_server(engine: &Engine) -> bool {
    engine.is_hosted() && envelope_net::reach() == Reach::Public
}

/// Between a server on the internet and a mail server, a password and every
/// message go through many hands: never in the clear, whatever the person
/// chose. In a network of one's own that is one's own business.
pub(crate) fn check_account(engine: &Engine, config: &AccountConfig) -> Result<(), CallError> {
    let mail = [&config.imap, &config.smtp];
    let urls = [&config.caldav_url, &config.carddav_url];
    if on_a_public_server(engine)
        && (mail
            .into_iter()
            .flatten()
            .any(|server| server.security == Security::None)
            || urls.into_iter().flatten().any(|url| in_the_clear(url)))
    {
        return Err(CallError::invalid(
            "Envelope Cloud only connects to mail, calendar and contact servers with encryption \
             (TLS or STARTTLS).",
        ));
    }
    Ok(())
}

/// The same for an Exchange server, whose address the person may name.
pub(crate) fn check_exchange(engine: &Engine, url: Option<&str>) -> Result<(), CallError> {
    if on_a_public_server(engine) && url.is_some_and(in_the_clear) {
        return Err(CallError::invalid(
            "The address of the Exchange server has to start with https://.",
        ));
    }
    Ok(())
}

/// Read as whoever connects reads it: `http:host` and `HTTP:\\host` are
/// `http://host` as well. What is no address at all fails later.
fn in_the_clear(url: &str) -> bool {
    Url::parse(url.trim()).is_ok_and(|url| url.scheme() == "http")
}

/// The AI providers to choose from. A server has none next to it.
pub(crate) fn ai_presets(engine: &Engine) -> Vec<AiPresetView> {
    let mut presets = Engine::ai_presets();
    if on_a_public_server(engine) {
        presets.retain(|p| !p.local);
    }
    presets
}

/// A server asks AI providers on the internet and no others: `localhost` is
/// the server itself there, and the networks around it are its own. Mail goes
/// a long way to them, so never in the clear.
///
/// Where a name really leads is checked as it is connected to (envelope-net).
pub(crate) fn check_ai(engine: &Engine, settings: &AiSettings) -> Result<(), CallError> {
    if !on_a_public_server(engine) {
        return Ok(());
    }
    let mut address = settings.base_url.trim().to_string();
    if address.is_empty() {
        // The provider's own is meant.
        address = Engine::ai_presets()
            .into_iter()
            .find(|p| p.id == settings.provider)
            .map(|p| p.base_url)
            .unwrap_or_default();
    }
    let url = Url::parse(&address)
        .map_err(|_| CallError::invalid("The address of the AI provider is not valid."))?;
    if !url.host().is_some_and(|host| on_the_internet(&host)) {
        return Err(CallError::invalid(
            "Envelope Cloud cannot reach an AI server on your computer or in your network. \
             Choose a provider on the internet.",
        ));
    }
    if url.scheme() != "https" {
        return Err(CallError::invalid(
            "The address of the AI provider has to start with https://.",
        ));
    }
    Ok(())
}

/// The same for the settings in use: a mailbox may have come from a computer.
pub(crate) fn check_ai_in_use(engine: &Engine) -> Result<(), CallError> {
    let settings = engine.ai_settings()?;
    // The engine says it when AI is off.
    if settings.enabled {
        check_ai(engine, &settings)?;
    }
    Ok(())
}

/// Whether a host can be one on the internet, and not only this machine or
/// one in a network at home or at work.
fn on_the_internet(host: &Host<&str>) -> bool {
    /// Names for private use (RFC 6761, 6762 and 8375, and ICANN's), and one
    /// that many routers give out.
    const PRIVATE: [&str; 5] = [".localhost", ".local", ".internal", ".home.arpa", ".lan"];
    match host {
        Host::Ipv4(ip) => envelope_net::is_public(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => envelope_net::is_public(IpAddr::V6(*ip)),
        Host::Domain(name) => {
            // Lower case already: `Url` sees to it.
            let name = name.trim_end_matches('.');
            name.contains('.') && !PRIVATE.iter().any(|end| name.ends_with(end))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_an_address_without_encryption_however_it_is_written() {
        for open in [
            "http://dav.example.com/",
            " HTTP://dav.example.com",
            "http:/dav.example.com/",
            "http:dav.example.com",
            r"http:\\dav.example.com",
            "ht\ttp://dav.example.com",
        ] {
            assert!(in_the_clear(open), "{open:?}");
        }
        for closed in ["https://dav.example.com/", "https:dav.example.com", "", "x"] {
            assert!(!in_the_clear(closed), "{closed:?}");
        }
    }

    #[test]
    fn finds_the_longest_text() {
        for (json, longest) in [
            ("7", 0),
            (r#""""#, 0),
            (r#"{ "a": "four", "b": ["sixsix", null] }"#, 6),
            // As it is written, and what is escaped does not end it.
            (r#"["a\"b\\", "c"]"#, 6),
            (r#"{ "a long name": "short" }"#, 11),
        ] {
            assert_eq!(measure(json).1, longest, "{json}");
        }
    }

    /// A command that is renamed must not lose its longer texts.
    #[test]
    fn commands_with_long_texts_exist() {
        let long = crate::commands::COMMANDS
            .iter()
            .filter(|c| longest_text(c.name) > TEXT);
        assert_eq!(long.count(), 11);
    }

    #[test]
    fn counts_values_and_not_what_only_looks_like_them() {
        for (json, count) in [
            ("7", 1),
            (r#""a, [b], {c}""#, 1),
            (r#""a \" , , \\""#, 1),
            ("[0,0,0]", 4),
            (r#"{ "a": 1, "b": [true, null], "c": "x,\"y" }"#, 6),
            (r#"[["\\"], [","]]"#, 5),
        ] {
            assert_eq!(measure(json).0, count, "{json}");
        }
    }

    #[test]
    fn tells_the_internet_from_what_is_near() {
        let there = |address: &str| {
            let url = Url::parse(address).expect(address);
            url.host().is_some_and(|host| on_the_internet(&host))
        };
        for address in [
            "https://openrouter.ai/api/v1",
            "https://llm.example.com:8443/v1",
            "https://example.com./v1",
            "https://localhost.example.com",
            "https://8.8.8.8/v1",
            "https://[2001:4860:4860::8888]/v1",
        ] {
            assert!(there(address), "{address}");
        }
        for address in [
            "http://localhost:11434/v1",
            "http://LOCALHOST/v1",
            "http://localhost./v1",
            "http://ollama:11434",
            "http://my.localhost",
            "http://nas.local/v1",
            "http://metadata.google.internal/",
            "http://box.home.arpa",
            "http://pc.lan./v1",
            // Every way to write an address of this machine or its network.
            "http://127.0.0.1:11434/v1",
            "http://127.1/v1",
            "http://2130706433/v1",
            "http://0x7f.0.0.1/v1",
            "http://0.0.0.0:11434/v1",
            "http://10.0.0.5/v1",
            "http://192.168.1.20:1234/v1",
            "http://169.254.169.254/latest",
            "http://[::1]:11434/v1",
            "http://[::ffff:127.0.0.1]/v1",
            "http://[fd00::1]/v1",
        ] {
            assert!(!there(address), "{address}");
        }
    }
}
