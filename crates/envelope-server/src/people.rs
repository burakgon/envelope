//! What whoever runs the server can do beside the running one, with the same
//! environment: see who has an account, delete one, and say who may invite.

use std::io::{BufRead, Write};

use chrono::DateTime;
use envelope_accounts::{Accounts, Somebody};
use uuid::Uuid;

use crate::config::Wrong;

pub const USAGE: &str = "\
envelope-server                      runs the service
envelope-server people               lists the accounts
envelope-server remove <id> [--yes]  deletes an account and its mailbox; asks first, without --yes
envelope-server may-invite <id> yes|no
                                     lets somebody invite others, in their settings, or no longer

All of them take their settings from the environment (docs/CLOUD.md, \"Configuration\").";

/// What the program is started for.
#[derive(Debug, PartialEq, Eq)]
pub enum Wanted {
    Service,
    People,
    Remove { id: Uuid, sure: bool },
    MayInvite { id: Uuid, may: bool },
}

impl Wanted {
    /// `None` for anything else: a mistyped command must not start a second
    /// server.
    pub fn read(arguments: &[String]) -> Option<Wanted> {
        let remove = |id: &str, sure| {
            let id = id.parse().ok()?;
            Some(Wanted::Remove { id, sure })
        };
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match arguments[..] {
            [] => Some(Wanted::Service),
            ["people"] => Some(Wanted::People),
            ["remove", id] => remove(id, false),
            ["remove", id, "--yes"] | ["remove", "--yes", id] => remove(id, true),
            ["may-invite", id, answer @ ("yes" | "no")] => {
                let id = id.parse().ok()?;
                let may = answer == "yes";
                Some(Wanted::MayInvite { id, may })
            }
            _ => None,
        }
    }
}

/// A line for each account, and for each that is deleted but not gone yet.
pub async fn list(accounts: &Accounts, out: &mut impl Write) -> Result<(), Wrong> {
    let people = accounts.people().await.map_err(failed)?;
    let leaving = accounts.leaving().await.map_err(failed)?;
    for somebody in &people {
        writeln!(out, "{}", line(somebody)).map_err(unwritten)?;
    }
    for id in leaving {
        writeln!(out, "{id}  deleted, but the mailbox is not erased yet").map_err(unwritten)?;
    }
    Ok(())
}

/// Deletes an account, once whoever asks has seen whose it is. The running
/// server does the rest ([`crate::account::finish_leaving`]).
pub async fn remove(
    accounts: &Accounts,
    id: Uuid,
    sure: bool,
    typed: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(), Wrong> {
    let Some(somebody) = accounts.somebody(id).await.map_err(failed)? else {
        let leaving = accounts.leaving().await.map_err(failed)?;
        return Err(Wrong(if leaving.contains(&id) {
            "this account is deleted already, but its mailbox is not erased yet".into()
        } else {
            "nobody has this id".into()
        }));
    };
    writeln!(out, "{}", line(&somebody)).map_err(unwritten)?;
    if !sure && !agreed(typed, out).map_err(unwritten)? {
        return Err(Wrong("nothing is deleted".into()));
    }
    accounts.leave(id).await.map_err(|e| {
        Wrong(format!(
            "it may be deleted or not, so do this once more: {e:?}"
        ))
    })?;
    writeln!(
        out,
        "Deleted. Within five minutes the running server ends what is open and erases the mailbox."
    )
    .map_err(unwritten)
}

/// Lets somebody invite others, or no longer. The running server needs nothing
/// said: it asks the database.
pub async fn may_invite(
    accounts: &Accounts,
    id: Uuid,
    may: bool,
    out: &mut impl Write,
) -> Result<(), Wrong> {
    if !accounts.let_invite(id, may).await.map_err(failed)? {
        return Err(Wrong("nobody has this id".into()));
    }
    if let Some(somebody) = accounts.somebody(id).await.map_err(failed)? {
        writeln!(out, "{}", line(&somebody)).map_err(unwritten)?;
    }
    Ok(())
}

fn agreed(typed: &mut impl BufRead, out: &mut impl Write) -> std::io::Result<bool> {
    write!(
        out,
        "This cannot be undone. Type \"delete\" to delete the account and its mailbox: "
    )?;
    out.flush()?;
    let mut word = String::new();
    typed.read_line(&mut word)?;
    Ok(word.trim() == "delete")
}

fn failed(error: envelope_cloud::Error) -> Wrong {
    Wrong(format!("accounts: {error:?}"))
}

fn unwritten(error: std::io::Error) -> Wrong {
    Wrong(error.to_string())
}

/// Id, name, when made, when last here, ways to sign in, agents, and whether
/// they may invite.
fn line(somebody: &Somebody) -> String {
    let some = |many: i64, one: &str, more: &str| match many {
        0 => None,
        1 => Some(one.to_owned()),
        _ => Some(format!("{many} {more}")),
    };
    let ways: Vec<String> = [
        some(somebody.passkeys, "passkey", "passkeys"),
        some(somebody.google, "Google", "Google accounts"),
        some(somebody.microsoft, "Microsoft", "Microsoft accounts"),
        some(somebody.recovery_code.into(), "recovery code", ""),
    ]
    .into_iter()
    .flatten()
    .collect();
    let ways = if ways.is_empty() {
        "no way to sign in".into()
    } else {
        ways.join(", ")
    };
    let agents = some(somebody.agents, "1 agent", "agents").unwrap_or("no agents".into());
    let invites = if somebody.may_invite {
        "  may invite"
    } else {
        ""
    };
    format!(
        // Quoted as a string of code is, so that no name can pass for more
        // than a name.
        "{}  {:?}  made {}  seen {}  {ways}  {agents}{invites}",
        somebody.id,
        somebody.name,
        time(somebody.created_at),
        time(somebody.seen_at),
    )
}

fn time(ms: i64) -> String {
    match DateTime::from_timestamp_millis(ms) {
        Some(time) => time.format("%Y-%m-%d %H:%M UTC").to_string(),
        None => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "3f0c1b9e-6a55-4d0e-9a63-1f6f0f7a2c11";

    fn read(arguments: &[&str]) -> Option<Wanted> {
        let arguments: Vec<String> = arguments.iter().map(|&a| a.to_owned()).collect();
        Wanted::read(&arguments)
    }

    #[test]
    fn only_what_is_meant_is_done() {
        let id = ID.parse().unwrap();
        assert_eq!(read(&[]), Some(Wanted::Service));
        assert_eq!(read(&["people"]), Some(Wanted::People));
        let remove = |sure| Some(Wanted::Remove { id, sure });
        assert_eq!(read(&["remove", ID]), remove(false));
        assert_eq!(read(&["remove", ID, "--yes"]), remove(true));
        assert_eq!(read(&["remove", "--yes", ID]), remove(true));
        let invite = |may| Some(Wanted::MayInvite { id, may });
        assert_eq!(read(&["may-invite", ID, "yes"]), invite(true));
        assert_eq!(read(&["may-invite", ID, "no"]), invite(false));
        for wrong in [
            &["remove"][..],
            &["remove", "Ada"],
            &["remove", ID, "yes"],
            &["remove", ID, ID],
            &["may-invite", ID],
            &["may-invite", ID, "maybe"],
            &["may-invite", "Ada", "yes"],
            &["people", ID],
            &["People"],
            &["serve"],
            &["--help"],
            &[""],
        ] {
            assert_eq!(read(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_line_says_who_it_is_and_nothing_else() {
        let mut somebody = Somebody {
            id: ID.parse().unwrap(),
            name: "Ada \u{1b}[2J\nLovelace".into(),
            created_at: 1_766_700_000_000,
            seen_at: 1_766_703_600_000,
            passkeys: 2,
            google: 1,
            microsoft: 0,
            recovery_code: true,
            agents: 1,
            may_invite: false,
        };
        assert_eq!(
            line(&somebody),
            format!(
                "{ID}  \"Ada \\u{{1b}}[2J\\nLovelace\"  made 2025-12-25 22:00 UTC  \
                 seen 2025-12-25 23:00 UTC  2 passkeys, Google, recovery code  1 agent"
            )
        );
        (somebody.passkeys, somebody.google) = (0, 0);
        (somebody.recovery_code, somebody.agents) = (false, 3);
        let line = line(&somebody);
        assert!(line.ends_with("  no way to sign in  3 agents"), "{line}");
        somebody.may_invite = true;
        let line = super::line(&somebody);
        assert!(line.ends_with("  3 agents  may invite"), "{line}");
    }

    #[test]
    fn it_takes_the_whole_word() {
        for (typed, yes) in [
            ("delete\n", true),
            (" delete \r\n", true),
            ("delete", true),
            ("", false),
            ("\n", false),
            ("y\n", false),
            ("yes\n", false),
            ("Delete\n", false),
            ("\ndelete\n", false),
        ] {
            let mut out = Vec::new();
            assert_eq!(
                agreed(&mut typed.as_bytes(), &mut out).unwrap(),
                yes,
                "{typed:?}"
            );
            assert!(String::from_utf8(out).unwrap().contains("cannot be undone"));
        }
    }
}
