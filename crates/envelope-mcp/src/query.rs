//! A search as agents write it: in the language of Gmail, which they know.
//! The engine passes over what it makes nothing of, which suits somebody who
//! is still typing. Here such a word would find everything, and agents tidy
//! up what they find: it is refused by name instead.

use std::iter::Peekable;
use std::str::Chars;

use chrono::NaiveDate;
use chrono_tz::Tz;
use envelope_core::model::{FolderRole, Mailbox};
use envelope_core::search::compile_in;
use rusqlite::types::Value;

use crate::access::Access;
use crate::fail::{Result, told};
use crate::text::quoted;
use crate::when::{self, When};

/// Trash or Junk, for a search in there: the list of everything is without
/// both.
pub fn left_out(query: &str) -> Option<FolderRole> {
    match parse(query).ok()? {
        Node::All(nodes) => nodes.iter().find_map(is_out),
        node => is_out(&node),
    }
}

/// Trash or Junk, when that is what a word names.
fn is_out(node: &Node) -> Option<FolderRole> {
    match node {
        Node::Word {
            key: Some(key),
            text,
            ..
        } if key == "in" || key == "label" => {
            FolderRole::parse(known_as(&text.to_lowercase())).filter(|r| is_left_out(*r))
        }
        _ => None,
    }
}

fn is_left_out(role: FolderRole) -> bool {
    matches!(role, FolderRole::Trash | FolderRole::Junk)
}

/// The engine's name of a mailbox that has several.
fn known_as(name: &str) -> &str {
    match name {
        "spam" => "junk",
        "draft" => "drafts",
        "bin" => "trash",
        name => name,
    }
}

/// A condition on the messages `m`, as the engine's lists take it.
pub type Condition = (String, Vec<Value>);

const FORMS: &str = "Understood are from: to: cc: subject: filename:, has:attachment, has:invite, \
is:unread, is:read, is:starred, is:replied, is:vip, in:inbox, label:\"Name\", before:2026-12-01, \
after:2026-11-01, newer_than:7d, older_than:2w (h, d, w, m, y), larger:5M, smaller:100K, OR, a minus \
before what must not match, and (groups). To look for the text itself put it in quotes.";

/// Characters, words and groups within groups of one search: more of them
/// keep the database busy for seconds.
const LONG: usize = 1000;
const WORDS: usize = 40;
const DEEP: usize = 8;

/// The operators there are, as the engine has them.
const KEYS: &[&str] = &[
    "from",
    "to",
    "cc",
    "bcc",
    "subject",
    "filename",
    "has",
    "is",
    "in",
    "label",
    "account",
    "before",
    "after",
    "older",
    "newer",
    "older_than",
    "newer_than",
    "larger",
    "smaller",
];

/// Those of them whose values are words of the text.
const IN_TEXT: &[&str] = &["from", "to", "cc", "bcc", "subject", "filename"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Word {
        key: Option<String>,
        text: String,
        exact: bool,
    },
    Not(Box<Node>),
    All(Vec<Node>),
    Any(Vec<Node>),
}

/// What stands between two spaces.
enum Item {
    Node(Node),
    Or,
    And,
    Not,
}

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
    words: usize,
}

/// The words of a search in something other than mail: all have to be there.
pub fn words(query: &str) -> Result<Vec<String>> {
    short(query)?;
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.len() > WORDS {
        return too_many();
    }
    Ok(words)
}

fn short(query: &str) -> Result<()> {
    if query.chars().count() > LONG {
        return told(format!(
            "That search is too long: {LONG} characters are the limit."
        ));
    }
    Ok(())
}

fn too_many<T>() -> Result<T> {
    told(format!(
        "That search has too many words: {WORDS} are the limit."
    ))
}

fn parse(query: &str) -> Result<Node> {
    short(query)?;
    Reader {
        rest: query.chars().peekable(),
        words: 0,
    }
    .group(None, None, 0)
}

impl Reader<'_> {
    /// Whether the word ends here: at a space, the end, or that of its group.
    fn ends(&mut self, close: Option<char>) -> bool {
        self.rest
            .peek()
            .is_none_or(|c| c.is_whitespace() || Some(*c) == close)
    }

    /// All up to `close`, or to the end. Words in it without an operator of
    /// their own have `key`: from:(ana OR ben).
    fn group(&mut self, close: Option<char>, key: Option<&str>, deep: usize) -> Result<Node> {
        if deep > DEEP {
            return told("That search has too many groups within groups.");
        }
        let one_sided = || told("OR and NOT need something to look for next to them.");
        let mut all: Vec<Node> = Vec::new();
        let (mut or, mut not) = (false, false);
        loop {
            while self.rest.next_if(|c| c.is_whitespace()).is_some() {}
            if self.rest.peek().is_none() || self.rest.next_if(|c| Some(*c) == close).is_some() {
                break;
            }
            let mut node = match self.item(close, key, deep)? {
                Item::Or if or || not || all.is_empty() => return one_sided(),
                Item::Or => {
                    or = true;
                    continue;
                }
                // Everything has to match as it is.
                Item::And => continue,
                Item::Not => {
                    not = !not;
                    continue;
                }
                Item::Node(node) => node,
            };
            if std::mem::take(&mut not) {
                node = Node::Not(Box::new(node));
            }
            // OR is about its two neighbours only.
            match all.last_mut().filter(|_| std::mem::take(&mut or)) {
                Some(Node::Any(some)) => some.push(node),
                Some(before) => {
                    let first = std::mem::replace(before, Node::All(Vec::new()));
                    *before = Node::Any(vec![first, node]);
                }
                None => all.push(node),
            }
        }
        if or || not {
            return one_sided();
        }
        Ok(match all.len() {
            1 => all.remove(0),
            _ => Node::All(all),
        })
    }

    fn item(&mut self, close: Option<char>, key: Option<&str>, deep: usize) -> Result<Item> {
        self.words += 1;
        if self.words > WORDS {
            return too_many();
        }
        if self.rest.next_if_eq(&'-').is_some() {
            if self.ends(close) {
                return Ok(Item::Node(word(None, "-")));
            }
            return Ok(match self.item(close, key, deep)? {
                Item::Node(node) => Item::Node(Node::Not(Box::new(node))),
                other => other,
            });
        }
        if let Some(node) = self.wrapped(key, deep)? {
            return Ok(Item::Node(node));
        }
        self.plain(close, key, deep)
    }

    /// Something in quotes, parentheses or braces.
    fn wrapped(&mut self, key: Option<&str>, deep: usize) -> Result<Option<Node>> {
        let Some(open) = self
            .rest
            .next_if(|c| matches!(c, '"' | '“' | '”' | '(' | '{'))
        else {
            return Ok(None);
        };
        Ok(Some(match open {
            '(' => self.group(Some(')'), key, deep + 1)?,
            // Gmail's other way to say OR.
            '{' => match self.group(Some('}'), key, deep + 1)? {
                Node::All(some) => Node::Any(some),
                one => one,
            },
            _ => {
                let mut text = String::new();
                for c in self.rest.by_ref() {
                    if matches!(c, '"' | '“' | '”') {
                        break;
                    }
                    text.push(c);
                }
                Node::Word {
                    key: key.map(Into::into),
                    text,
                    exact: true,
                }
            }
        }))
    }

    fn plain(&mut self, close: Option<char>, key: Option<&str>, deep: usize) -> Result<Item> {
        let mut text = String::new();
        // Of (see (this)), the first one that closes belongs to the word.
        let mut inner = 0;
        while !(self.ends(None) || (inner == 0 && self.ends(close))) {
            let Some(c) = self.rest.next() else { break };
            match c {
                '(' => inner += 1,
                ')' => inner -= 1,
                // Not in 10:30.
                ':' if text.starts_with(char::is_alphabetic)
                    && text.chars().all(|c| c.is_alphanumeric() || c == '_') =>
                {
                    return self.operator(&text, close, deep).map(Item::Node);
                }
                _ => {}
            }
            text.push(c);
        }
        Ok(match text.as_str() {
            "OR" | "|" | "||" => Item::Or,
            "AND" | "&&" => Item::And,
            "NOT" => Item::Not,
            _ => Item::Node(word(key, &text)),
        })
    }

    /// What follows `name:`.
    fn operator(&mut self, name: &str, close: Option<char>, deep: usize) -> Result<Node> {
        let key = name.to_lowercase();
        let known = KEYS.contains(&key.as_str());
        if self.ends(close) {
            if known {
                return told(format!(
                    "Nothing stands after {key}: in that search. Write {key}: and what to look for without a space between them."
                ));
            }
            // A word before a colon, as in “Re: lunch”.
            return Ok(word(None, name));
        }
        if known && let Some(node) = self.wrapped(Some(&key), deep)? {
            return Ok(node);
        }
        let mut text = String::new();
        while !self.ends(close) {
            text.extend(self.rest.next());
        }
        if known {
            return Ok(word(Some(&key), &text));
        }
        // An address on the web.
        if text.starts_with("//") {
            return Ok(word(None, &format!("{name}:{text}")));
        }
        let hint = match key.as_str() {
            "category" => " For a kind of mail there is the argument `category`.",
            _ => "",
        };
        told(format!(
            "{} is not understood in a search.{hint} {FORMS}",
            quoted(&format!("{name}:{text}"), 60)
        ))
    }
}

fn word(key: Option<&str>, text: &str) -> Node {
    Node::Word {
        key: key.map(Into::into),
        text: text.into(),
        exact: false,
    }
}

/// How the engine is told.
enum Said {
    /// In its own language, so that all words are looked up in one go.
    Words(String, Words),
    That(Condition),
    /// It says to look everywhere.
    Everything,
    /// Signs only: there is nothing in it to look for.
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Words {
    /// One that the engine takes between ORs.
    Plain,
    /// One with an operator or a minus.
    One,
    Several,
}

struct Search<'a> {
    access: &'a Access,
    tz: Tz,
    /// The list searched leaves out Trash and Junk.
    all: bool,
}

/// What `query` asks for in `list`, or None when that is everything in it.
pub fn condition(
    access: &Access,
    query: &str,
    list: &Mailbox,
    tz: Tz,
) -> Result<Option<Condition>> {
    if query.trim().is_empty() {
        return Ok(None);
    }
    let search = Search {
        access,
        tz,
        all: matches!(list, Mailbox::Everything),
    };
    match search.say(&parse(query)?)? {
        Said::Everything => Ok(None),
        Said::Nothing => told(format!(
            "There is nothing to look for in {}: it has no letters or digits.",
            quoted(query, 60)
        )),
        said => search.condition(said).map(Some),
    }
}

impl Search<'_> {
    fn condition(&self, said: Said) -> Result<Condition> {
        match said {
            Said::That(c) => Ok(c),
            // Each word was looked at before.
            Said::Words(text, _) => match compile_in(&text, self.tz) {
                Some(c) => Ok(c),
                None => told("That search is not understood."),
            },
            Said::Everything | Said::Nothing => {
                told("in:anywhere can't be an alternative, or be left out: it is all there is.")
            }
        }
    }

    fn say(&self, node: &Node) -> Result<Said> {
        match node {
            Node::Word { key, text, exact } => self.word(key.as_deref(), text, *exact),
            // Without Trash and Junk: so it is already.
            Node::Not(node) if self.all && is_out(node).is_some() => Ok(Said::Everything),
            Node::Not(node) => Ok(match self.say(node)? {
                Said::Nothing => Said::Nothing,
                Said::Words(w, Words::Plain | Words::One) if !w.starts_with('-') => {
                    Said::Words(format!("-{w}"), Words::One)
                }
                said => {
                    let (sql, values) = self.condition(said)?;
                    Said::That((format!("NOT ({sql})"), values))
                }
            }),
            Node::Any(nodes) => {
                let mut some = Vec::new();
                for node in nodes {
                    match self.say(node)? {
                        Said::Nothing => {}
                        said => some.push(said),
                    }
                }
                if some.is_empty() {
                    return Ok(Said::Nothing);
                }
                let plain: Vec<&str> = some
                    .iter()
                    .filter_map(|s| match s {
                        Said::Words(w, Words::Plain) => Some(w.as_str()),
                        _ => None,
                    })
                    .collect();
                if plain.len() == some.len() {
                    return Ok(Said::Words(plain.join(" OR "), Words::Several));
                }
                self.joined(some, " OR ").map(Said::That)
            }
            Node::All(nodes) => {
                let (mut words, mut rest) = (Vec::new(), Vec::new());
                let mut everything = false;
                for node in nodes {
                    match self.say(node)? {
                        Said::Words(w, _) => words.push(w),
                        Said::That(c) => rest.push(Said::That(c)),
                        Said::Everything => everything = true,
                        Said::Nothing => {}
                    }
                }
                let words =
                    (!words.is_empty()).then(|| Said::Words(words.join(" "), Words::Several));
                Ok(match (words, rest.is_empty()) {
                    (Some(words), true) => words,
                    (None, true) if everything => Said::Everything,
                    (None, true) => Said::Nothing,
                    (words, false) => {
                        Said::That(self.joined(words.into_iter().chain(rest).collect(), " AND ")?)
                    }
                })
            }
        }
    }

    fn joined(&self, some: Vec<Said>, with: &str) -> Result<Condition> {
        let (mut sql, mut values) = (Vec::new(), Vec::new());
        for said in some {
            let (s, v) = self.condition(said)?;
            sql.push(format!("({s})"));
            values.extend(v);
        }
        Ok((format!("({})", sql.join(with)), values))
    }

    fn word(&self, key: Option<&str>, text: &str, exact: bool) -> Result<Said> {
        let Some(key) = key else {
            // In quotes a colon is a sign like others.
            let said = if exact {
                format!("\"{}\"", text.replace(':', " "))
            } else {
                text.to_string()
            };
            return Ok(match compile_in(&said, self.tz) {
                Some(_) => Said::Words(said, Words::Plain),
                None => Said::Nothing,
            });
        };
        let value = text.trim();
        let mut value = value.to_string();
        match key {
            "from" | "to" | "cc" | "bcc" => {
                if value.eq_ignore_ascii_case("me") {
                    let (mine, _) = self.access.my_addresses()?;
                    let mine = mine.iter().map(|a| word(Some(key), a)).collect();
                    return self.say(&Node::Any(mine));
                }
                if !exact && value.contains([',', ';', '|']) {
                    return told(format!(
                        "{} names several people. Write {key}:(ana OR ben).",
                        quoted(&format!("{key}:{value}"), 60)
                    ));
                }
            }
            // Stars are no mailbox with every provider.
            "in" | "label" if ["starred", "flagged"].contains(&&*value.to_lowercase()) => {
                return self.word(Some("is"), "starred", false);
            }
            "in" | "label" => match self.place(&value)? {
                Some(place) => value = place,
                None => return Ok(Said::Everything),
            },
            "account" => value.clone_from(&self.access.account_named(&value)?.email),
            "before" | "older" | "after" | "newer" => {
                if let Some(at) = self.moment(&value) {
                    let than = if matches!(key, "before" | "older") {
                        "<"
                    } else {
                        ">="
                    };
                    return Ok(Said::That((
                        format!("m.date {than} ?"),
                        vec![Value::Integer(at)],
                    )));
                }
                return self.unknown(key, &value);
            }
            _ => {}
        }
        let said = format!("{key}:\"{value}\"");
        match compile_in(&said, self.tz) {
            // What the engine does not know there it looks for in the text.
            Some((sql, _)) if IN_TEXT.contains(&key) || !sql.contains(" MATCH ") => {
                Ok(Said::Words(said, Words::One))
            }
            _ => self.unknown(key, &value),
        }
    }

    fn unknown(&self, key: &str, value: &str) -> Result<Said> {
        let hint = match key {
            "has" => format!(" For files of a kind write filename:{}.", quoted(value, 20)),
            _ => String::new(),
        };
        told(format!(
            "{} is not understood in a search.{hint} {FORMS}",
            quoted(&format!("{key}:{value}"), 60)
        ))
    }

    /// The start of a day, or a time, on the person's clock.
    fn moment(&self, text: &str) -> Option<i64> {
        let day = |f| NaiveDate::parse_from_str(text, f).ok();
        match when::parse(text, self.tz, false) {
            Ok(When::Day(day)) => Some(when::day_start(day, self.tz)),
            Ok(When::At(at)) => Some(at),
            Err(_) => day("%Y/%m/%d")
                .or_else(|| day("%d.%m.%Y"))
                .map(|d| when::day_start(d, self.tz)),
        }
    }

    /// The mailbox or label of that name, as the engine finds it. None is
    /// everywhere.
    fn place(&self, name: &str) -> Result<Option<String>> {
        let name = match name.to_lowercase().as_str() {
            "anywhere" | "all" => return Ok(None),
            name => known_as(name).to_string(),
        };
        let folders = self.access.folders()?;
        let mut found = folders
            .iter()
            .filter(|f| {
                f.role.is_some_and(|r| r.as_str() == name)
                    || f.name.to_lowercase() == name
                    || f.path.to_lowercase() == name
            })
            .peekable();
        // An inbox or an archive is something everybody knows, whether there
        // is one here or not.
        let role = FolderRole::parse(&name);
        if found.peek().is_none() && role.is_none() {
            return told(format!(
                "There is no mailbox or label {}. `list_accounts` lists them.",
                quoted(&name, 60)
            ));
        }
        // Beside something else, as in `in:trash OR from:ana`.
        if self.all
            && role.is_some_and(is_left_out)
            && found.all(|f| f.role.is_some_and(is_left_out))
        {
            return told(format!(
                "Trash and Junk are left out unless `mailbox` names them: set `mailbox` to {}.",
                quoted(&name, 60)
            ));
        }
        Ok(Some(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A search as it was understood.
    fn read(query: &str) -> String {
        fn show(node: &Node) -> String {
            let some = |all: &[Node], with: &str| {
                format!("({})", all.iter().map(show).collect::<Vec<_>>().join(with))
            };
            match node {
                Node::Word { key, text, exact } => {
                    let text = if *exact {
                        format!("“{text}”")
                    } else {
                        text.clone()
                    };
                    key.as_ref()
                        .map_or_else(|| text.clone(), |k| format!("{k}={text}"))
                }
                Node::Not(node) => format!("!{}", show(node)),
                Node::All(all) => some(all, " & "),
                Node::Any(all) => some(all, " | "),
            }
        }
        match parse(query) {
            Ok(node) => show(&node),
            Err(crate::fail::Fail::Told(why)) => {
                format!(
                    "✗ {}",
                    why.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
                )
            }
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn groups_and_alternatives_are_read_as_gmail_reads_them() {
        for (query, is) in [
            ("roadmap review", "(roadmap & review)"),
            ("a b OR c d", "(a & (b | c) & d)"),
            ("a OR b OR c", "(a | b | c)"),
            ("from:ana OR from:ben", "(from=ana | from=ben)"),
            (
                "from:(ana OR ben) is:unread",
                "((from=ana | from=ben) & is=unread)",
            ),
            ("subject:(big plan)", "(subject=big & subject=plan)"),
            ("{from:ana from:ben} x", "((from=ana | from=ben) & x)"),
            ("(a b) OR c", "((a & b) | c)"),
            ("-from:ana -(a OR b)", "(!from=ana & !(a | b))"),
            ("NOT from:ana AND b", "(!from=ana & b)"),
            (
                "From:\"Ana Doe\" \"exact: words\"",
                "(from=“Ana Doe” & “exact: words”)",
            ),
            ("label:“Big Things”", "label=“Big Things”"),
            ("Re: lunch at 10:30", "(Re & lunch & at & 10:30)"),
            ("https://example.com/a?b=c", "https://example.com/a?b=c"),
            ("invoice (final) f(x) :)", "(invoice & final & f(x) & :))"),
            ("(see f(x)) y", "((see & f(x)) & y)"),
            ("-", "-"),
            ("a - b", "(a & - & b)"),
        ] {
            assert_eq!(read(query), is, "{query}");
        }
    }

    #[test]
    fn what_says_nothing_is_a_mistake() {
        for query in [
            "category:newsletters",
            "rfc822msgid:x",
            "kimden:ana",
            "from: ana",
            "is:",
            "OR a",
            "a OR",
            "a OR OR b",
            "a NOT",
            "from:(a OR)",
            &"(".repeat(20),
            &"a ".repeat(200),
            &"a".repeat(3000),
        ] {
            assert!(read(query).starts_with('✗'), "{query}: {}", read(query));
        }
    }

    #[test]
    fn the_operators_are_those_of_the_engine() {
        for key in KEYS {
            let value = match *key {
                "has" => "attachment",
                "is" => "unread",
                "older_than" | "newer_than" => "7d",
                "larger" | "smaller" => "5M",
                k if k.starts_with(['b', 'a', 'o', 'n']) && k != "account" && k != "bcc" => {
                    "2026-12-01"
                }
                _ => "x",
            };
            // As a word it would be looked up in the text.
            let (sql, _) = compile_in(&format!("{key}:\"{value}\""), Tz::UTC).unwrap();
            let (text, _) = compile_in(&format!("x{key}:\"{value}\""), Tz::UTC).unwrap();
            assert!(IN_TEXT.contains(key) || sql != text, "{key}");
        }
    }
}
