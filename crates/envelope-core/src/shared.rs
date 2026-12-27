//! Mailboxes at Microsoft 365 that are shared with the person, such as the
//! `info@` of a company. Nobody signs in to one: whoever may open it does so
//! with an account of their own ([`AccountConfig::shared_through`]). Here it is
//! an account beside the others, with its mail and nothing else.
//!
//! Microsoft does not tell which mailboxes somebody may open. So they are added
//! by their address, and looked into before they are.

use envelope_graph::{GraphClient, GraphError, MessageDeltaOptions};
use serde::{Deserialize, Serialize};

use crate::db::mail::{self, AccountRow};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::{Account, AccountConfig, AccountKind, AuthMethod, EngineEvent};
use crate::oauth::Authorized;
use crate::sync::calendar::open_mailbox;

#[cfg(test)]
mod tests;

/// A shared mailbox to add, as the person wrote it down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedMailbox {
    pub email: String,
    /// The name people see when mail comes from it.
    #[serde(default)]
    pub name: String,
}

impl AccountRow {
    pub(crate) fn is_shared(&self) -> bool {
        self.config.shared_through.is_some()
    }

    /// The account that signs in for it: itself, but for a shared mailbox.
    pub(crate) fn signs_in_with(&self) -> i64 {
        self.config.shared_through.unwrap_or(self.id)
    }

    /// The address of its mailbox, where that is not the one of whoever signs
    /// in.
    pub(crate) fn shared_address(&self) -> Option<String> {
        self.is_shared().then(|| self.email.clone())
    }
}

/// Whether Microsoft lets Envelope open the mailbox of an account: a sign-in
/// is asked about shared ones only once somebody wants one.
pub(crate) async fn is_allowed(engine: &Engine, account: &AccountRow) -> Result<()> {
    if account.is_shared()
        && engine.tokens.opens_shared(account.signs_in_with()).await == Some(false)
    {
        return Err(Error::Auth(
            "Microsoft has to ask you again whether Envelope may open mailboxes that are shared with you."
                .into(),
        ));
    }
    Ok(())
}

/// Does with a mailbox what keeping up with it takes. Its inbox opens for
/// somebody who was given that folder alone, too. But Exchange keeps in the
/// mailbox itself how far its messages have been read, and goes on from there
/// only for whoever may open all of it.
async fn look_into(mailbox: &GraphClient) -> std::result::Result<(), GraphError> {
    mailbox.mail_folder("inbox").await?;
    let one = MessageDeltaOptions {
        select: vec!["id".into()],
        page_size: Some(1),
        ..MessageDeltaOptions::default()
    };
    let first = mailbox.message_delta("inbox", None, &one).await?;
    mailbox
        .message_delta("inbox", Some(&first.next), &one)
        .await?;
    Ok(())
}

/// Why a mailbox does not open, in words that help.
fn closed(e: GraphError, email: &str, opener: &str) -> Error {
    let unknown = ["ErrorInvalidUser", "Request_ResourceNotFound"];
    let elsewhere = [
        "MailboxNotEnabledForRESTAPI",
        "MailboxNotSupportedForRESTAPI",
    ];
    let is = |codes: &[&str]| {
        e.code()
            .is_some_and(|c| codes.iter().any(|code| c.eq_ignore_ascii_case(code)))
    };
    if is(&unknown) || is(&elsewhere) {
        return Error::NotFound(format!(
            "a mailbox {email} at Microsoft 365, in the organization of {opener}"
        ));
    }
    match e.status() {
        // Of a mailbox that is not theirs to open, Exchange may also say that
        // it has no such folder.
        Some(403 | 404) => Error::NotShared(format!(
            "{opener} may not open {email}. An administrator allows it at Microsoft 365, with “Read and manage” and “Send as” in the settings of the mailbox. It can take an hour until that counts."
        )),
        _ => crate::sync::calendar::graph_err(e),
    }
}

impl Engine {
    /// The shared mailboxes that open with the sign-in of an account.
    pub(crate) fn shared_with(&self, id: i64) -> Result<Vec<i64>> {
        let all = self.db.read(mail::list_accounts)?;
        let shared = all
            .into_iter()
            .filter(|a| a.config.shared_through == Some(id));
        Ok(shared.map(|a| a.id).collect())
    }

    /// Adds a mailbox that is shared with the person and opens with the
    /// account `through`. `None`: Microsoft has to ask them first, which a
    /// sign-in for this mailbox does ([`Engine::begin_sign_in`]).
    pub async fn add_shared_mailbox(
        &self,
        through: i64,
        mailbox: &SharedMailbox,
    ) -> Result<Option<Account>> {
        let opener = self.account_row(through)?;
        if opener.kind != AccountKind::Microsoft || opener.is_shared() {
            return Err(Error::Invalid(
                "A shared mailbox opens with an account of yours at Microsoft 365.".into(),
            ));
        }
        let email = mailbox.email.trim().to_lowercase();
        let (user, domain) = email.split_once('@').unwrap_or_default();
        if user.is_empty() || !domain.contains('.') || email.contains(char::is_whitespace) {
            return Err(Error::Invalid("Enter a valid e-mail address".into()));
        }
        let is_here = |engine: &Engine| -> Result<bool> {
            let all = engine.db.read(mail::list_accounts)?;
            Ok(all.iter().any(|a| a.email.eq_ignore_ascii_case(&email)))
        };
        let twice = || Error::Invalid(format!("{email} is in Envelope already."));
        if is_here(self)? {
            return Err(twice());
        }
        if self.tokens.opens_shared(through).await != Some(true) {
            return Ok(None);
        }
        look_into(&open_mailbox(self, through, Some(email.clone()))?)
            .await
            .map_err(|e| closed(e, &email, &opener.email))?;
        if is_here(self)? {
            return Err(twice());
        }

        let config = AccountConfig {
            auth: AuthMethod::OAuthMicrosoft,
            shared_through: Some(through),
            ..AccountConfig::default()
        };
        let name = match mailbox.name.trim() {
            "" => user,
            name => name,
        };
        let color = self.next_color()?;
        let id = self.db.write(|tx| {
            let kind = AccountKind::Microsoft;
            mail::insert_account(tx, kind, &opener.provider, &email, name, &color, &config)
        })?;
        tracing::info!(account = id, through, "a shared mailbox was added");
        self.start_worker(id);
        self.emit(EngineEvent::AccountsChanged);
        self.account(id).map(Some)
    }

    /// Ends a sign-in that was for a shared mailbox, and adds that.
    pub(crate) async fn add_authorized_mailbox(
        &self,
        auth: Authorized,
        mailbox: &SharedMailbox,
    ) -> Result<Account> {
        let all = self.db.read(mail::list_accounts)?;
        let is_theirs = |a: &AccountRow| {
            a.kind == AccountKind::Microsoft && a.email.eq_ignore_ascii_case(&auth.email)
        };
        if !all.iter().any(is_theirs) {
            return Err(Error::Invalid(format!(
                "You signed in with {}, which is not in Envelope. Sign in with the account that opens the mailbox.",
                auth.email
            )));
        }
        let opener = self.add_authorized(auth).await?;
        self.add_shared_mailbox(opener.id, mailbox)
            .await?
            .ok_or_else(|| {
                Error::Invalid("Microsoft did not let Envelope open shared mailboxes.".into())
            })
    }

    /// A shared mailbox that somebody signed in to itself is an account like
    /// any other from now on.
    pub(crate) fn has_own_sign_in(&self, account: &AccountRow) -> Result<()> {
        let config = AccountConfig {
            shared_through: None,
            ..account.config.clone()
        };
        self.db.write(|tx| {
            tx.execute(
                "UPDATE accounts SET config = ? WHERE id = ?",
                rusqlite::params![serde_json::to_string(&config)?, account.id],
            )?;
            Ok(())
        })?;
        self.emit(EngineEvent::AccountsChanged);
        Ok(())
    }

    /// Somebody signed in again with an account: the mailboxes it opens need
    /// not wait until they are tried the next time.
    pub(crate) fn open_shared_again(&self, id: i64) -> Result<()> {
        for shared in self.shared_with(id)? {
            self.stop_worker(shared);
            if self.account_row(shared)?.enabled {
                self.start_worker(shared);
            }
        }
        Ok(())
    }
}
