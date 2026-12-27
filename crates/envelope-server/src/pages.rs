//! The pages for everybody: privacy, terms, and what each version brought.
//! What they say about whoever runs this server comes from the configuration;
//! the rest is true of the software.

use axum::Router;
use axum::response::Html;
use axum::routing::get;
use http::HeaderValue;
use http::header::CONTENT_SECURITY_POLICY;

use crate::changelog;

/// Who runs the server, for the people who use it.
#[derive(Clone, Default)]
pub struct Operator {
    pub name: Option<String>,
    /// An e-mail address or a link.
    pub contact: Option<String>,
    /// Where the servers are, as in "Frankfurt, Germany".
    pub place: Option<String>,
}

const FRAME: &str = include_str!("../pages/frame.html");
const PRIVACY: &str = include_str!("../pages/privacy.html");
const TERMS: &str = include_str!("../pages/terms.html");

pub fn router(operator: &Operator) -> Router {
    let page = |title: &str, body: &str| {
        let html = render(title, body, operator);
        get(move || async move {
            (
                [(
                    CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(
                        "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; \
                         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
                    ),
                )],
                Html(html),
            )
        })
    };
    Router::new()
        .route("/privacy", page("Privacy", PRIVACY))
        .route("/terms", page("Terms", TERMS))
        .route("/changelog", page("What’s new", &changelog::page()))
}

fn render(title: &str, body: &str, operator: &Operator) -> String {
    let name = operator.name.as_deref().map(escape);
    let contact = operator.contact.as_deref().map(|c| {
        let shown = escape(c);
        if c.starts_with("https://") {
            format!("<a href=\"{shown}\">{shown}</a>")
        } else if c.contains('@') {
            format!("<a href=\"mailto:{shown}\">{shown}</a>")
        } else {
            shown
        }
    });
    let place = operator
        .place
        .as_deref()
        .map(|p| format!(" in {}", escape(p)))
        .unwrap_or_default();
    let body = body
        .replace(
            "{operator}",
            name.as_deref().unwrap_or("whoever gave you its address"),
        )
        .replace(
            "{contact}",
            contact
                .as_deref()
                .unwrap_or("ask whoever gave you its address"),
        )
        .replace("{place}", &place);
    FRAME.replace("{title}", title).replace("{body}", &body)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_name_who_runs_the_server() {
        let operator = Operator {
            name: Some("Mail & Co <x>".into()),
            contact: Some("privacy@example.com".into()),
            place: Some("Frankfurt, Germany".into()),
        };
        for body in [PRIVACY, TERMS] {
            let page = render("A page", body, &operator);
            assert!(page.contains("Mail &amp; Co &lt;x&gt;"));
            assert!(page.contains("mailto:privacy@example.com"));
            let bare = render("A page", body, &Operator::default());
            for page in [page, bare] {
                for left in ["{operator}", "{contact}", "{place}", "{title}", "{body}"] {
                    assert!(!page.contains(left), "{left}");
                }
            }
        }
    }
}
