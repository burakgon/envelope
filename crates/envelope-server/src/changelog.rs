//! What each version of Envelope brought, as a page for everybody: the
//! project's `CHANGELOG.md`, which GitHub and the app show as well
//! (`src/lib/utils/changelog.ts`).

use pulldown_cmark::{CowStr, Event, Parser, Tag, html};

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");
const FILES: &str = "https://github.com/burakgon/envelope/blob/v";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The versions that are out, the newest first, each with the day it came out
/// and its text. What comes next is left out.
fn versions() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    CHANGELOG.split("\n## [").skip(1).filter_map(|part| {
        let (head, text) = part.split_once('\n')?;
        let (version, date) = head.split_once(']')?;
        let is_out = version.starts_with(|c: char| c.is_ascii_digit());
        is_out.then(|| (version, date.trim_start_matches([' ', '—']), text))
    })
}

/// `2026-12-27` in words.
fn day(date: &str) -> Option<String> {
    let mut parts = date.split('-').map(|n| n.parse::<usize>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let month = MONTHS.get(month.checked_sub(1)?)?;
    Some(format!("{day} {month} {year}"))
}

/// The body of the page.
pub fn page() -> String {
    let mut page = String::from(
        "<h1>What’s new</h1>\n<p class=\"when\">What each version of Envelope brought. In a browser and on a \
         phone you always have the newest one, and the app for Linux updates itself.</p>\n",
    );
    for (version, date, text) in versions() {
        let when = day(date).unwrap_or_default();
        page.push_str(&format!(
            "<h2 id=\"v{version}\"><a href=\"#v{version}\">{version}</a> \
             <time datetime=\"{date}\">{when}</time></h2>\n"
        ));
        // Other files of the project, as they were in that version.
        let text = Parser::new(text).map(|event| match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) if !dest_url.contains(':') => Event::Start(Tag::Link {
                link_type,
                dest_url: CowStr::from(format!("{FILES}{version}/{dest_url}")),
                title,
                id,
            }),
            event => event,
        });
        html::push_html(&mut page, text);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_is_on_the_page_and_nothing_that_is_not_out() {
        let page = page();
        let all: Vec<_> = versions().collect();
        // Raising the version without a word about it is a mistake.
        assert_eq!(all[0].0, env!("CARGO_PKG_VERSION"));
        assert_eq!(all.last().map(|v| v.0), Some("0.1.0"));
        let listed = CHANGELOG.matches("\n## [").count();
        assert_eq!(all.len(), listed - 1, "all but what comes next");
        for (version, date, text) in all {
            assert!(day(date).is_some(), "{version} came out on “{date}”");
            assert!(text.contains("- "), "{version}");
            assert!(
                page.contains(&format!("<h2 id=\"v{version}\">")),
                "{version}"
            );
        }
        assert!(!page.contains("Unreleased"));
        // Links lead somewhere from here, and none is left as it was written.
        for link in page.split("href=\"").skip(1) {
            assert!(
                link.starts_with("https://") || link.starts_with("#v"),
                "{link:.80}"
            );
        }
        assert!(!page.contains("]("));
        assert_eq!(day("2026-12-07").as_deref(), Some("7 December 2026"));
        for wrong in ["", "2026", "2026-13-01", "soon"] {
            assert_eq!(day(wrong), None);
        }
    }
}
