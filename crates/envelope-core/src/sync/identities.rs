//! Sending addresses kept by the provider become identities: Gmail's send-as
//! aliases, with their names, reply-to addresses and signatures, and the
//! aliases of a mailbox at Microsoft 365.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use envelope_google::{SendAsAlias, VerificationStatus};
use tokio_util::sync::CancellationToken;

use crate::db::contacts as cdb;
use crate::db::mail::AccountRow;
use crate::db::misc;
use crate::engine::Engine;
use crate::error::Result;
use crate::model::{AccountKind, AuthMethod, EngineEvent, Identity};

/// Account state key: the signature last taken from Gmail for each address.
/// A signature still equal to it was not edited in Envelope and may follow
/// changes made in Gmail.
const IMPORTED: &str = "gmailAliases";
/// Account state key: the aliases last seen at Microsoft. One of them that
/// has no identity was removed here, and does not come back.
const SEEN: &str = "microsoftAliases";
/// How often the provider is asked again: somebody may have added one there.
const AGAIN: Duration = Duration::from_secs(24 * 60 * 60);

fn non_empty(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The identity changes for `aliases`: identities to write, and the new
/// record of imported signatures.
fn plan(
    account: &AccountRow,
    existing: &[Identity],
    aliases: &[SendAsAlias],
    imported: &HashMap<String, Option<String>>,
) -> (Vec<Identity>, HashMap<String, Option<String>>) {
    let mut writes = Vec::new();
    let mut record = HashMap::new();
    for alias in aliases {
        if alias.verification_status == VerificationStatus::Pending {
            continue;
        }
        let key = alias.email.to_lowercase();
        let signature = non_empty(alias.signature_html.as_deref());
        match existing
            .iter()
            .find(|i| i.email.eq_ignore_ascii_case(&alias.email))
        {
            Some(identity) => {
                let mut updated = identity.clone();
                let current = non_empty(identity.signature.as_deref());
                let last = imported.get(&key).cloned().flatten();
                if current == last && current != signature {
                    updated.signature = signature.clone();
                }
                if updated.reply_to.is_none() {
                    updated.reply_to = alias.reply_to.clone();
                }
                if updated != *identity {
                    writes.push(updated);
                }
            }
            None => writes.push(Identity {
                id: 0,
                account_id: account.id,
                name: alias
                    .display_name
                    .clone()
                    .unwrap_or_else(|| account.name.clone()),
                email: alias.email.clone(),
                reply_to: alias.reply_to.clone(),
                signature: signature.clone(),
                is_default: false,
            }),
        }
        record.insert(key, signature);
    }
    (writes, record)
}

/// Brings the account's identities in line with its Gmail send-as aliases.
pub(crate) async fn import_gmail_aliases(engine: &Engine, account: &AccountRow) -> Result<()> {
    let client = super::calendar::google_client(engine, account.id)?;
    let aliases = client
        .list_send_as()
        .await
        .map_err(super::calendar::google_err)?;
    let imported: HashMap<String, Option<String>> = account
        .state
        .get(IMPORTED)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let existing: Vec<Identity> = engine
        .identities()?
        .into_iter()
        .filter(|i| i.account_id == account.id)
        .collect();
    let (writes, record) = plan(account, &existing, &aliases, &imported);
    let changed = !writes.is_empty();
    engine.db.write(|tx| {
        for identity in &writes {
            misc::upsert_identity(tx, identity)?;
        }
        cdb::set_account_state_value(tx, account.id, IMPORTED, &serde_json::to_value(&record)?)
    })?;
    if changed {
        engine.emit(EngineEvent::AccountsChanged);
    }
    Ok(())
}

/// The aliases of a mailbox at Microsoft that become identities, and all of
/// them, to know later which were removed here.
fn plan_microsoft(
    account: &AccountRow,
    existing: &[Identity],
    aliases: &[String],
    seen: &BTreeSet<String>,
) -> (Vec<Identity>, BTreeSet<String>) {
    let name = existing.iter().find(|i| i.is_default);
    let name = name.map_or(&account.name, |i| &i.name);
    let (mut writes, mut record) = (Vec::new(), BTreeSet::new());
    for alias in aliases {
        let key = alias.to_lowercase();
        // The address every organization has at Microsoft itself. Nobody
        // writes from it.
        if key.ends_with(".onmicrosoft.com") {
            continue;
        }
        let known = seen.contains(&key)
            || key.eq_ignore_ascii_case(&account.email)
            || existing.iter().any(|i| i.email.eq_ignore_ascii_case(&key));
        if record.insert(key) && !known {
            writes.push(Identity {
                id: 0,
                account_id: account.id,
                name: name.clone(),
                email: alias.clone(),
                reply_to: None,
                // The usual one may name an address that people are not to
                // see with this one.
                signature: None,
                is_default: false,
            });
        }
    }
    (writes, record)
}

/// Adds the aliases of an account's mailbox at Microsoft to its identities.
async fn import_microsoft_aliases(engine: &Engine, account: &AccountRow) -> Result<()> {
    let client = super::calendar::graph_client(engine, account.id)?;
    let found = client
        .mailbox_addresses()
        .await
        .map_err(super::calendar::graph_err)?;
    // The account may be there by the name its owner signs in with.
    let addresses: Vec<String> = found.main.into_iter().chain(found.others).collect();
    let seen: BTreeSet<String> = account
        .state
        .get(SEEN)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let mut existing = engine.identities()?;
    existing.retain(|i| i.account_id == account.id);
    let (writes, record) = plan_microsoft(account, &existing, &addresses, &seen);
    tracing::info!(
        account = account.id,
        there = record.len(),
        new = writes.len(),
        "aliases at Microsoft"
    );
    if record == seen {
        return Ok(());
    }
    engine.db.write(|tx| {
        for identity in &writes {
            misc::upsert_identity(tx, identity)?;
        }
        cdb::set_account_state_value(tx, account.id, SEEN, &serde_json::to_value(&record)?)
    })?;
    if !writes.is_empty() {
        engine.emit(EngineEvent::AccountsChanged);
    }
    Ok(())
}

/// Keeps the addresses an account may write from as its provider has them.
pub(super) async fn follow(engine: Engine, account_id: i64, stop: CancellationToken) {
    loop {
        // A grant from before the permission for settings cannot list those
        // of Gmail.
        if let Err(e) = engine.refresh_addresses(account_id).await {
            tracing::info!(account_id, "its provider does not tell its addresses: {e}");
        }
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(AGAIN) => {}
        }
    }
}

/// Whether an account's provider can say which addresses it may write from.
pub(super) fn are_told(account: &AccountRow) -> bool {
    match account.kind {
        AccountKind::Gmail => account.config.auth == AuthMethod::OAuthGoogle,
        // Only of whoever signs in.
        AccountKind::Microsoft => !account.is_shared(),
        AccountKind::Imap | AccountKind::Exchange => false,
    }
}

impl Engine {
    /// Asks again which addresses an account may write from, where its server
    /// can say so. Elsewhere the person writes them down.
    pub async fn refresh_addresses(&self, account_id: i64) -> Result<()> {
        let account = self.account_row(account_id)?;
        match account.kind {
            _ if !are_told(&account) => Ok(()),
            AccountKind::Microsoft => import_microsoft_aliases(self, &account).await,
            _ => import_gmail_aliases(self, &account).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AccountConfig;

    fn alias(email: &str, name: Option<&str>, signature: Option<&str>) -> SendAsAlias {
        SendAsAlias {
            email: email.into(),
            display_name: name.map(Into::into),
            reply_to: None,
            signature_html: signature.map(Into::into),
            is_primary: false,
            is_default: false,
            treat_as_alias: true,
            verification_status: VerificationStatus::Accepted,
            smtp: None,
        }
    }

    fn identity(id: i64, email: &str, signature: Option<&str>) -> Identity {
        Identity {
            id,
            account_id: 1,
            name: "Ada".into(),
            email: email.into(),
            reply_to: None,
            signature: signature.map(Into::into),
            is_default: id == 1,
        }
    }

    fn account(kind: AccountKind, email: &str) -> AccountRow {
        AccountRow {
            id: 1,
            kind,
            provider: String::new(),
            email: email.into(),
            name: "Ada Lovelace".into(),
            label: None,
            color: String::new(),
            config: AccountConfig::default(),
            state: serde_json::Value::Null,
            sort_order: 0,
            enabled: true,
        }
    }

    #[test]
    fn aliases_at_microsoft_come_once() {
        let account = account(AccountKind::Microsoft, "ada@contoso.com");
        let aliases = [
            "Ada@contoso.com",
            "a@contoso.com",
            "A@contoso.com",
            "ada@contoso.onmicrosoft.com",
            "a@fabrikam.com",
        ]
        .map(String::from);
        let own = [identity(1, "ada@contoso.com", Some("<b>Ada</b>"))];
        let (writes, seen) = plan_microsoft(&account, &own, &aliases, &BTreeSet::new());
        let new: Vec<&str> = writes.iter().map(|i| i.email.as_str()).collect();
        assert_eq!(new, ["a@contoso.com", "a@fabrikam.com"]);
        assert!(writes.iter().all(|i| i.name == "Ada" && !i.is_default));
        // Its owner may not want people to see both together.
        assert!(writes.iter().all(|i| i.signature.is_none()));
        // One that was removed here stays away, and a later one comes.
        let kept = [own[0].clone(), identity(2, "a@contoso.com", None)];
        let later = [&aliases[..], &["new@contoso.com".into()]].concat();
        let (writes, seen) = plan_microsoft(&account, &kept, &later, &seen);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].email, "new@contoso.com");
        // The same again changes nothing.
        let (writes, same) = plan_microsoft(&account, &kept, &later, &seen);
        assert!(writes.is_empty());
        assert_eq!(same, seen);
    }

    #[test]
    fn imports_aliases_without_overwriting_local_edits() {
        let account = account(AccountKind::Gmail, "ada@gmail.com");
        let mut pending = alias("new@example.com", None, None);
        pending.verification_status = VerificationStatus::Pending;
        let aliases = [
            alias("ada@gmail.com", Some("Ada"), Some("<b>Ada</b>")),
            alias("Work@Example.com", Some("Ada L."), Some("<i>Work</i>")),
            alias("edited@example.com", None, Some("<p>Gmail v2</p>")),
            pending,
        ];
        let existing = [
            identity(1, "ada@gmail.com", None),
            identity(2, "edited@example.com", Some("<p>My own</p>")),
        ];
        let imported = HashMap::from([(
            "edited@example.com".to_string(),
            Some("<p>Gmail v1</p>".to_string()),
        )]);
        let (writes, record) = plan(&account, &existing, &aliases, &imported);

        // The primary address takes Gmail's signature (it had none).
        assert_eq!(writes[0].id, 1);
        assert_eq!(writes[0].signature.as_deref(), Some("<b>Ada</b>"));
        // A new alias becomes an identity with its own name.
        assert_eq!(writes[1].id, 0);
        assert_eq!(writes[1].name, "Ada L.");
        assert_eq!(writes[1].email, "Work@Example.com");
        // A signature edited in Envelope stays; pending aliases are skipped.
        assert_eq!(writes.len(), 2);
        assert_eq!(
            record.get("edited@example.com"),
            Some(&Some("<p>Gmail v2</p>".to_string()))
        );
        assert!(!record.contains_key("new@example.com"));

        // Once imported, a later Gmail change follows through.
        let synced = [
            identity(1, "ada@gmail.com", Some("<b>Ada</b>")),
            identity(3, "work@example.com", Some("<i>Work</i>")),
        ];
        let changed = [
            alias("ada@gmail.com", Some("Ada"), Some("<b>Ada Lovelace</b>")),
            alias("work@example.com", Some("Ada L."), Some("<i>Work</i>")),
        ];
        let (writes, _) = plan(&account, &synced, &changed, &record);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].signature.as_deref(), Some("<b>Ada Lovelace</b>"));
    }
}
