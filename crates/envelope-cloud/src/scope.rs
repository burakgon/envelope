use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! scopes {
    ($($(#[$doc:meta])* $variant:ident = $name:literal),+ $(,)?) => {
        /// One thing a grant may allow.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Scope { $($(#[$doc])* $variant),+ }

        impl Scope {
            pub const ALL: &[Scope] = &[$(Scope::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(Scope::$variant => $name),+ }
            }
        }

        impl FromStr for Scope {
            type Err = ();
            fn from_str(s: &str) -> Result<Scope, ()> {
                match s { $($name => Ok(Scope::$variant),)+ _ => Err(()) }
            }
        }
    };
}

scopes! {
    MailRead = "mail.read",
    /// Flags, labels, moves and snoozing; never deleting for good.
    MailModify = "mail.modify",
    MailDraft = "mail.draft",
    MailSend = "mail.send",
    CalendarRead = "calendar.read",
    CalendarWrite = "calendar.write",
    ContactsRead = "contacts.read",
    ContactsWrite = "contacts.write",
    TasksRead = "tasks.read",
    TasksWrite = "tasks.write",
    /// Envelope's own apps: everything, as the person.
    App = "app",
}

/// A set of scopes, written as OAuth does: names with spaces between.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Scopes(u32);

impl Scopes {
    pub fn none() -> Scopes {
        Scopes(0)
    }

    /// Everything an agent can be given (not [`Scope::App`]).
    pub fn agent() -> Scopes {
        Scope::ALL
            .iter()
            .copied()
            .filter(|s| *s != Scope::App)
            .collect()
    }

    pub fn contains(self, scope: Scope) -> bool {
        self.0 & (1 << scope as u8) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn is_subset(self, of: Scopes) -> bool {
        self.0 & !of.0 == 0
    }

    pub fn intersection(self, other: Scopes) -> Scopes {
        Scopes(self.0 & other.0)
    }

    pub fn union(self, other: Scopes) -> Scopes {
        Scopes(self.0 | other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Scope> {
        Scope::ALL
            .iter()
            .copied()
            .filter(move |s| self.contains(*s))
    }

    /// The known ones of a space-separated list; others are left out, as
    /// OAuth lets a server do.
    pub fn parse(list: &str) -> Scopes {
        list.split_ascii_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect()
    }
}

impl FromIterator<Scope> for Scopes {
    fn from_iter<I: IntoIterator<Item = Scope>>(iter: I) -> Scopes {
        Scopes(iter.into_iter().fold(0, |bits, s| bits | 1 << s as u8))
    }
}

impl fmt::Display for Scopes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            f.write_str(s.as_str())?;
        }
        Ok(())
    }
}

impl fmt::Debug for Scopes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Scopes({self})")
    }
}

/// A list of names in JSON.
impl Serialize for Scopes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter().map(Scope::as_str))
    }
}

impl<'de> Deserialize<'de> for Scopes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Scopes, D::Error> {
        let names = Vec::<String>::deserialize(d)?;
        Ok(names.iter().filter_map(|n| n.parse().ok()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_written_and_read_as_oauth_does() {
        let s = Scopes::parse("mail.read  calendar.write profile mail.read");
        assert_eq!(s.to_string(), "mail.read calendar.write");
        assert!(s.contains(Scope::MailRead) && !s.contains(Scope::MailSend));
        assert!(s.is_subset(Scopes::agent()));
        assert!(!Scopes::agent().contains(Scope::App));
        assert!(!Scopes::parse("app").is_subset(Scopes::agent()));
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"["mail.read","calendar.write"]"#
        );
        assert_eq!(
            serde_json::from_str::<Scopes>(r#"["mail.read","calendar.write","x"]"#).unwrap(),
            s
        );
        assert_eq!(Scopes::parse(""), Scopes::none());
    }
}
