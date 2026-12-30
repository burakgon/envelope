//! Search query language → SQL over the FTS5 index.
//!
//! Supported syntax (Gmail-like):
//! `words`, `"exact phrase"`, `-exclude`, `a OR b`, `from:`, `to:`, `cc:`,
//! `subject:`, `filename:`, `has:attachment`, `has:invite`, `is:unread`,
//! `is:read`, `is:starred`, `is:draft`, `is:replied`, `is:vip`, `in:<folder>`,
//! `account:<address or name>`,
//! `label:<name>`, `before:YYYY-MM-DD`, `after:YYYY-MM-DD`, `older_than:7d`,
//! `newer_than:2w`, `larger:5M`, `smaller:100K`.

use chrono::{Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::types::Value;
use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

/// A parsed token.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Term {
        text: String,
        quoted: bool,
        negated: bool,
    },
    Op {
        key: String,
        value: String,
        negated: bool,
    },
    Or,
}

/// How much of a query counts, in characters and words: more than a pasted
/// paragraph. Each word is one more look through all mail.
const MAX_QUERY: usize = 2_000;
const MAX_WORDS: usize = 100;

fn tokenize(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().take(MAX_QUERY).collect();
    let mut i = 0;
    while i < chars.len() && tokens.len() < MAX_WORDS {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let negated = chars[i] == '-' && i + 1 < chars.len() && !chars[i + 1].is_whitespace();
        if negated {
            i += 1;
        }
        // Read a word that may contain key:"quoted value".
        let mut word = String::new();
        let mut quoted = false;
        while i < chars.len() && !chars[i].is_whitespace() {
            if chars[i] == '"' {
                quoted = true;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    word.push(chars[i]);
                    i += 1;
                }
                i += 1;
            } else {
                word.push(chars[i]);
                i += 1;
            }
        }
        if word.is_empty() {
            continue;
        }
        if !quoted && !negated && word == "OR" {
            tokens.push(Token::Or);
            continue;
        }
        if let Some((key, value)) = word.split_once(':')
            && !key.is_empty()
            && !value.is_empty()
            && key.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
            && KNOWN_KEYS.contains(&key.to_ascii_lowercase().as_str())
        {
            tokens.push(Token::Op {
                key: key.to_ascii_lowercase(),
                value: value.to_string(),
                negated,
            });
            continue;
        }
        tokens.push(Token::Term {
            text: word,
            quoted,
            negated,
        });
    }
    tokens
}

const KNOWN_KEYS: &[&str] = &[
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
    "older_than",
    "newer_than",
    "larger",
    "smaller",
    "older",
    "newer",
];

/// FTS5-safe phrase for a piece of text (with optional prefix match).
fn fts_phrase(text: &str, prefix: bool) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    if words.is_empty() {
        return None;
    }
    let phrase = format!("\"{}\"", words.join(" ").replace('"', "\"\""));
    Some(if prefix { format!("{phrase}*") } else { phrase })
}

/// The start of a day in `tz`.
fn parse_date(s: &str, tz: Tz) -> Option<i64> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(s, "%Y/%m/%d"))
        .or_else(|_| NaiveDate::parse_from_str(s, "%d.%m.%Y"))
        .ok()?;
    Some(crate::auto_reply::day_start(d, tz).timestamp_millis())
}

fn parse_relative(s: &str) -> Option<i64> {
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit())?);
    let n: i64 = num.parse().ok()?;
    let d = match unit {
        "d" => Duration::try_days(n),
        "w" => Duration::try_weeks(n),
        "m" => Duration::try_days(n.checked_mul(30)?),
        "y" => Duration::try_days(n.checked_mul(365)?),
        "h" => Duration::try_hours(n),
        _ => return None,
    }?;
    Some(Utc::now().checked_sub_signed(d)?.timestamp_millis())
}

fn parse_size(s: &str) -> Option<i64> {
    let s = s.to_ascii_uppercase();
    let (num, mult) = if let Some(n) = s.strip_suffix("MB").or_else(|| s.strip_suffix('M')) {
        (n, 1024 * 1024)
    } else if let Some(n) = s.strip_suffix("KB").or_else(|| s.strip_suffix('K')) {
        (n, 1024)
    } else if let Some(n) = s.strip_suffix("GB").or_else(|| s.strip_suffix('G')) {
        (n, 1024 * 1024 * 1024)
    } else {
        (s.as_str(), 1)
    };
    let n: f64 = num.trim().parse().ok()?;
    Some((n * mult as f64) as i64)
}

const IS: &[&str] = &[
    "unread",
    "read",
    "vips",
    "starred",
    "flagged",
    "important",
    "draft",
    "replied",
    "answered",
    "snoozed",
];
const HAS: &[&str] = &[
    "attachments",
    "file",
    "invite",
    "event",
    "calendar",
    "unsubscribe",
    "list",
];

/// Whether `value` can still become one that `key` knows. The app searches at
/// every letter, and is not to find nothing until the last one is there.
fn is_unfinished(key: &str, value: &str) -> bool {
    let begins = |known: &[&str]| {
        let value = value.to_ascii_lowercase();
        known.iter().any(|k| k.starts_with(&value))
    };
    match key {
        "is" => begins(IS),
        "has" => begins(HAS),
        // A day or an age, up to its last digit or its unit.
        _ => {
            value.len() < 10
                && value
                    .chars()
                    .all(|c| c.is_ascii_digit() || "-/.".contains(c))
        }
    }
}

/// [`compile_in`] for whoever sits at this computer: days are those of its
/// time zone.
pub fn compile(query: &str) -> Option<(String, Vec<Value>)> {
    compile_in(query, crate::calendar::system_time_zone())
}

/// The SQL condition (over `messages m`) for a query, or `None` if empty.
/// Days in it are those of the person's zone, `tz`.
pub fn compile_in(query: &str, tz: Tz) -> Option<(String, Vec<Value>)> {
    let tokens = tokenize(query);
    if tokens.is_empty() {
        return None;
    }
    let mut conds: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    let mut fts_must: Vec<String> = Vec::new();
    let mut fts_not: Vec<String> = Vec::new();
    let last_term_index = tokens.iter().rposition(|t| {
        matches!(
            t,
            Token::Term {
                quoted: false,
                negated: false,
                ..
            }
        )
    });

    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            Token::Or => {}
            Token::Term {
                text,
                quoted,
                negated,
            } => {
                // Typing-friendly: the last bare word matches as a prefix.
                let prefix = !quoted && Some(i) == last_term_index;
                let Some(mut expr) = fts_phrase(text, prefix || !quoted) else {
                    i += 1;
                    continue;
                };
                // Collapse "a OR b OR c".
                while i + 2 < tokens.len() && tokens[i + 1] == Token::Or {
                    if let Token::Term {
                        text: t2,
                        quoted: q2,
                        ..
                    } = &tokens[i + 2]
                        && let Some(e2) = fts_phrase(t2, !q2)
                    {
                        expr = format!("{expr} OR {e2}");
                    }
                    i += 2;
                }
                if *negated {
                    fts_not.push(expr);
                } else if expr.contains(" OR ") {
                    fts_must.push(format!("({expr})"));
                } else {
                    fts_must.push(expr);
                }
            }
            Token::Op {
                key,
                value,
                negated,
            } => {
                let column_term =
                    |col: &str| fts_phrase(value, true).map(|p| format!("{col} : {p}"));
                let (cond, fts): (Option<String>, Option<String>) = match key.as_str() {
                    "from" => (None, column_term("sender")),
                    "to" | "cc" | "bcc" => (None, column_term("recipients")),
                    "subject" => (None, column_term("subject")),
                    "filename" => (None, column_term("attachments")),
                    "has" => match value.to_ascii_lowercase().as_str() {
                        "attachment" | "attachments" | "file" => (Some("m.has_attachments = 1".into()), None),
                        "invite" | "event" | "calendar" => (Some("m.calendar_method IS NOT NULL".into()), None),
                        "unsubscribe" | "list" => (Some("m.list_unsubscribe IS NOT NULL".into()), None),
                        _ => (None, None),
                    },
                    "is" => match value.to_ascii_lowercase().as_str() {
                        "unread" => (Some("(m.flags & 1) = 0".into()), None),
                        "vip" | "vips" => (Some(crate::vip::FROM_VIP.into()), None),
                        "read" => (Some("(m.flags & 1) = 1".into()), None),
                        "starred" | "flagged" | "important" => (Some("(m.flags & 2) = 2".into()), None),
                        "draft" => (Some("(m.flags & 8) = 8".into()), None),
                        "replied" | "answered" => (Some("(m.flags & 4) = 4".into()), None),
                        "snoozed" => (Some("m.thread_id IN (SELECT id FROM threads WHERE snoozed_until IS NOT NULL)".into()), None),
                        _ => (None, None),
                    },
                    "in" | "label" => {
                        let v = value.to_lowercase();
                        if v == "anywhere" || v == "all" {
                            (None, None)
                        } else {
                            values.push(Value::Text(v.clone()));
                            values.push(Value::Text(v.clone()));
                            values.push(Value::Text(v));
                            (
                                Some(
                                    "m.id IN (SELECT mf.message_id FROM message_folders mf JOIN folders f ON f.id = mf.folder_id
                                      WHERE f.role = ? OR lower(f.name) = ? OR lower(f.path) = ?)"
                                        .into(),
                                ),
                                None,
                            )
                        }
                    }
                    // One account's mail, by its address or its name in the sidebar.
                    "account" => {
                        let v = value.to_lowercase();
                        values.push(Value::Text(v.clone()));
                        values.push(Value::Text(v));
                        (
                            Some(
                                "m.account_id IN (SELECT id FROM accounts
                                  WHERE lower(email) = ? OR lower(coalesce(label, '')) = ?)"
                                    .into(),
                            ),
                            None,
                        )
                    }
                    "before" | "older" => match parse_date(value, tz) {
                        Some(ts) => {
                            values.push(Value::Integer(ts));
                            (Some("m.date < ?".into()), None)
                        }
                        None => (None, None),
                    },
                    "after" | "newer" => match parse_date(value, tz) {
                        Some(ts) => {
                            values.push(Value::Integer(ts));
                            (Some("m.date >= ?".into()), None)
                        }
                        None => (None, None),
                    },
                    "older_than" => match parse_relative(value) {
                        Some(ts) => {
                            values.push(Value::Integer(ts));
                            (Some("m.date < ?".into()), None)
                        }
                        None => (None, None),
                    },
                    "newer_than" => match parse_relative(value) {
                        Some(ts) => {
                            values.push(Value::Integer(ts));
                            (Some("m.date >= ?".into()), None)
                        }
                        None => (None, None),
                    },
                    "larger" => match parse_size(value) {
                        Some(n) => {
                            values.push(Value::Integer(n));
                            (Some("m.size > ?".into()), None)
                        }
                        None => (None, None),
                    },
                    "smaller" => match parse_size(value) {
                        Some(n) => {
                            values.push(Value::Integer(n));
                            (Some("m.size < ?".into()), None)
                        }
                        None => (None, None),
                    },
                    _ => (None, None),
                };
                // What it does not know is searched as words, like a key nobody knows. Left out,
                // it would find everything.
                let fts = if cond.is_none()
                    && fts.is_none()
                    && !matches!(key.as_str(), "in" | "label")
                    && value.chars().any(char::is_alphanumeric)
                    && !(i + 1 == tokens.len() && is_unfinished(key, value))
                {
                    fts_phrase(&format!("{key} {value}"), true)
                } else {
                    fts
                };
                if let Some(c) = cond {
                    conds.push(if *negated { format!("NOT ({c})") } else { c });
                }
                if let Some(f) = fts {
                    if *negated {
                        fts_not.push(f);
                    } else {
                        fts_must.push(f);
                    }
                }
            }
        }
        i += 1;
    }

    // FTS conditions go first in the parameter list; build final SQL in order.
    let mut sql_parts: Vec<String> = Vec::new();
    let mut ordered: Vec<Value> = Vec::new();
    if !fts_must.is_empty() {
        sql_parts.push("m.id IN (SELECT rowid FROM message_fts WHERE message_fts MATCH ?)".into());
        ordered.push(Value::Text(fts_must.join(" AND ")));
    }
    for f in fts_not {
        sql_parts
            .push("m.id NOT IN (SELECT rowid FROM message_fts WHERE message_fts MATCH ?)".into());
        ordered.push(Value::Text(f));
    }
    sql_parts.extend(conds);
    ordered.extend(values);
    if sql_parts.is_empty() {
        return None;
    }
    Some((sql_parts.join(" AND "), ordered))
}

/// What a query looks for in the text itself: each a word or a phrase. What
/// must not be there, and what is about the message, is left out.
struct Wanted {
    words: Vec<String>,
    /// In quotes: the last word is meant as it stands, not as a beginning.
    whole: bool,
}

/// A letter as the index compares it: small, and without its accent.
fn plain(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let base = std::iter::once(c).nfd().next().unwrap_or(c);
    base.to_lowercase().next().unwrap_or(base)
}

/// The words of a text: where each begins and ends, and how it is compared.
fn words_of(text: &str) -> Vec<(usize, usize, String)> {
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut open = false;
    for (i, c) in text.char_indices() {
        // An accent that follows its letter belongs to the word.
        let mark = is_combining_mark(c);
        if !c.is_alphanumeric() && !(mark && open) {
            open = false;
            continue;
        }
        if !open {
            out.push((i, i, String::new()));
            open = true;
        }
        let word = out.last_mut().expect("just begun");
        word.1 = i + c.len_utf8();
        if !mark {
            word.2.push(plain(c));
        }
    }
    out
}

/// How much of a text is looked through, and how much of it is shown around
/// what was found.
const MAX_TEXT: usize = 20_000;
const BEFORE: usize = 56;
const PASSAGE: usize = 200;

/// Where the words of a query stand in a text: some of it from there on, in
/// one line. What somebody wrote comes before what is only quoted (`false`).
pub fn passage(text: &str, query: &str) -> Option<(String, bool)> {
    let wanted: Vec<Wanted> = tokenize(query)
        .into_iter()
        .filter_map(|t| match t {
            Token::Term {
                text,
                quoted,
                negated: false,
            } => {
                let words: Vec<String> = words_of(&text).into_iter().map(|w| w.2).collect();
                (!words.is_empty()).then_some(Wanted {
                    words,
                    whole: quoted,
                })
            }
            _ => None,
        })
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let text = match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => &text[..end],
        None => text,
    };
    let words = words_of(text);
    let stands = |at: usize, w: &Wanted| {
        let last = w.words.len() - 1;
        words.len() > at + last
            && w.words.iter().enumerate().all(|(i, x)| {
                let word = &words[at + i].2;
                word == x || (i == last && !w.whole && word.starts_with(x.as_str()))
            })
    };
    let hits: Vec<(usize, usize)> = (0..words.len())
        .filter_map(|at| wanted.iter().position(|w| stands(at, w)).map(|w| (at, w)))
        .collect();
    let quoted = |at: usize| {
        let line = text[..words[at].0].rfind('\n').map_or(0, |i| i + 1);
        text[line..].trim_start().starts_with('>')
    };
    // Where the most of them are together, the first such place.
    let near = |i: usize| {
        let from = hits[i].0;
        let all: std::collections::BTreeSet<usize> = hits[i..]
            .iter()
            .take_while(|(at, _)| at - from < 24)
            .map(|(_, w)| *w)
            .collect();
        all.len()
    };
    let best = (0..hits.len()).min_by_key(|&i| (quoted(hits[i].0), usize::MAX - near(i), i))?;
    let at = hits[best].0;
    let hit = words[at].0;

    // From the beginning of its sentence, if that isn't far.
    let part = text[..hit].rfind("\n\n").map_or(0, |i| i + 2);
    let near = words[..at]
        .iter()
        .map(|w| w.0)
        .find(|&from| from >= part && hit - from <= BEFORE)
        .unwrap_or(hit);
    let sentence = text[near..hit]
        .rmatch_indices(['.', '!', '?', ':'])
        .map(|(i, p)| near + i + p.len())
        .find(|&i| text[i..].starts_with(char::is_whitespace));
    let from = sentence.unwrap_or(near);
    let whole = sentence.is_some() || text[part..from].trim().is_empty();
    let mut out = String::from(if whole { "" } else { "… " });
    for line in text[from..].lines() {
        let line = line.trim_start_matches(['>', ' ', '\t']);
        for word in line.split_whitespace() {
            if out.chars().count() + word.chars().count() > PASSAGE {
                return Some((out.trim_end().into(), !quoted(at)));
            }
            out.push_str(word);
            out.push(' ');
        }
    }
    Some((out.trim_end().into(), !quoted(at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_shows_where_the_words_stand() {
        let text = "Hi Ann,\n\nthe week was long and there is much to tell.\nThe new projector for the room\nwill cost 480 euros, delivery included.\n\nBest, Bo\n\n> Did you find a projector?\n";
        let at = |q: &str| passage(text, q);
        // From the beginning of the sentence, in one line.
        let (found, own) = at("projector").unwrap();
        assert!(
            found.starts_with(
                "The new projector for the room will cost 480 euros, delivery included."
            ),
            "{found}"
        );
        assert!(own);
        // The place that says the most of it, a word's beginning is enough.
        assert!(at("euros deliv").unwrap().0.contains("480 euros, delivery"));
        // Only as it stands, in quotes.
        assert_eq!(at("\"project\""), None);
        assert!(at("\"new projector\"").is_some());
        // What is only quoted is said to be.
        assert!(!at("find").unwrap().1);
        // What is about the message, or must not be there, stands nowhere.
        assert_eq!(at("from:bo -delivery"), None);
        assert_eq!(at("nothing"), None);
    }

    #[test]
    fn a_passage_doesnt_mind_accents() {
        let (found, _) = passage("Yarın Café Zürich'te buluşalım.", "cafe zurich").unwrap();
        assert_eq!(found, "Yarın Café Zürich'te buluşalım.");
        // The same with the accents written after their letters.
        assert!(passage("Cafe\u{301} Zu\u{308}rich", "café zür").is_some());
        // Far from the beginning of its sentence it says that something is left out.
        let long = format!("{} needle here", "word ".repeat(60).trim());
        assert!(passage(&long, "needle").unwrap().0.starts_with("… word"));
        assert!(passage(&"x ".repeat(30_000), "needle").is_none());
    }

    #[test]
    fn plain_words_prefix_last() {
        let (sql, v) = compile_in("roadmap rev", Tz::UTC).unwrap();
        assert!(sql.contains("MATCH"));
        assert_eq!(v[0], Value::Text("\"roadmap\"* AND \"rev\"*".into()));
    }

    #[test]
    fn operators() {
        let (sql, v) = compile_in(
            "from:maya@northwind.design has:attachment is:unread -newsletter",
            Tz::UTC,
        )
        .unwrap();
        assert!(sql.contains("has_attachments = 1"));
        assert!(sql.contains("(m.flags & 1) = 0"));
        assert!(sql.contains("NOT IN"));
        assert_eq!(
            v[0],
            Value::Text("sender : \"maya northwind design\"*".into())
        );
        assert_eq!(v[1], Value::Text("\"newsletter\"*".into()));
    }

    #[test]
    fn quoted_and_or() {
        let (_, v) = compile_in("\"q4 roadmap\" berlin OR istanbul", Tz::UTC).unwrap();
        assert_eq!(
            v[0],
            Value::Text("\"q4 roadmap\" AND (\"berlin\"* OR \"istanbul\"*)".into())
        );
    }

    #[test]
    fn dates_and_sizes() {
        let (sql, v) = compile_in("after:2026-01-01 larger:2M in:inbox", Tz::UTC).unwrap();
        assert!(sql.contains("m.date >= ?"));
        assert!(sql.contains("m.size > ?"));
        assert!(v.contains(&Value::Integer(2 * 1024 * 1024)));
    }

    #[test]
    fn one_account() {
        let (sql, v) = compile_in("in:inbox account:Alex@Work.test", Tz::UTC).unwrap();
        assert!(sql.contains("m.account_id IN"));
        assert!(v.contains(&Value::Text("alex@work.test".into())));
    }

    #[test]
    fn vips() {
        let (sql, v) = compile_in("is:vip budget", Tz::UTC).unwrap();
        assert!(sql.contains(crate::vip::FROM_VIP));
        assert_eq!(v, [Value::Text("\"budget\"*".into())]);
    }

    /// A million words would take SQLite, and before it this, for ever.
    #[test]
    fn a_query_has_an_end() {
        for words in ["a OR ", "-a ", "in:a ", "from:a ", "a", "\"", "ğ "] {
            let query = words.repeat(1_000_000);
            if let Some((sql, values)) = compile_in(&query, Tz::UTC) {
                assert!(sql.len() < 50_000, "{words}: {}", sql.len());
                assert!(values.len() <= 3 * MAX_WORDS, "{words}");
            }
        }
    }

    /// Not everything, as if nothing was said.
    #[test]
    fn unknown_values_are_text() {
        for (query, words) in [
            ("is:foo", "\"is foo\"*"),
            ("has:Pictures", "\"has Pictures\"*"),
            ("before:yesterday", "\"before yesterday\"*"),
            ("after:2026-13-45", "\"after 2026 13 45\"*"),
            ("older_than:week", "\"older than week\"*"),
            ("larger:big", "\"larger big\"*"),
            ("is:unr maya", "\"is unr\"* AND \"maya\"*"),
        ] {
            let (_, v) = compile_in(query, Tz::UTC).unwrap();
            assert_eq!(v, [Value::Text(words.into())], "{query}");
        }
        let (sql, _) = compile_in("-is:foo", Tz::UTC).unwrap();
        assert!(sql.contains("NOT IN"));
        // Somebody is still typing.
        for query in [
            "is:unr",
            "has:att",
            "before:2026-1",
            "newer_than:7",
            "from:@",
            "in:anywhere",
        ] {
            assert_eq!(compile_in(query, Tz::UTC), None, "{query}");
            let (_, v) = compile_in(&format!("maya {query}"), Tz::UTC).unwrap();
            assert_eq!(v, [Value::Text("\"maya\"*".into())], "{query}");
        }
        // All that `is:` and `has:` know.
        for (key, known) in [("is", IS), ("has", HAS)] {
            for value in known {
                let (sql, _) = compile_in(&format!("{key}:{value} "), Tz::UTC).unwrap();
                assert!(!sql.contains("MATCH"), "{key}:{value}");
            }
        }
    }

    /// Clocks go over midnight there, or strike it twice.
    #[test]
    fn days_begin_with_their_first_moment() {
        for (query, tz, begins) in [
            (
                "after:2026-04-24",
                Tz::Africa__Cairo,
                "2026-04-23T22:00:00Z",
            ),
            (
                "after:2026-11-01",
                Tz::America__Havana,
                "2026-11-01T04:00:00Z",
            ),
        ] {
            let at = begins.parse::<chrono::DateTime<Utc>>().unwrap();
            let (sql, v) = compile_in(query, tz).unwrap();
            assert_eq!(sql, "m.date >= ?");
            assert_eq!(v, [Value::Integer(at.timestamp_millis())], "{query}");
        }
    }

    #[test]
    fn unknown_key_is_text() {
        let (_, v) = compile_in("http://example.com", Tz::UTC).unwrap();
        assert!(matches!(&v[0], Value::Text(t) if t.contains("example")));
    }
}
