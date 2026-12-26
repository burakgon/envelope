//! What every answer passes through: the headers that hold browsers to our
//! own origin, compression, and a log line that says how it went.

use std::time::Instant;

use axum::Router;
use axum::extract::{MatchedPath, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use http::header::{
    CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, HeaderName, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS,
};
use http::{HeaderValue, StatusCode};
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::predicate::Predicate;
use tower_http::compression::{CompressionLayer, CompressionLevel};
use url::Url;

use crate::metrics;

pub fn layers(routes: Router, public_url: &Url) -> Router {
    let secure = public_url.scheme() == "https";
    routes.layer(
        ServiceBuilder::new()
            .layer(middleware::from_fn(log))
            .layer(middleware::from_fn(move |request, next| {
                protect(secure, request, next)
            }))
            .layer(CatchPanicLayer::new())
            .layer(
                CompressionLayer::new()
                    // Our processor time against the traffic it saves: the
                    // edge compresses again, and better, for the browser.
                    .quality(CompressionLevel::Fastest)
                    .compress_when(Whole),
            ),
    )
}

/// Compresses text that is there as a whole. Never a stream: events, and the
/// spaces that keep a slow answer alive, would wait in the compressor.
#[derive(Clone, Copy)]
struct Whole;

impl Predicate for Whole {
    fn should_compress<B: http_body::Body>(&self, response: &http::Response<B>) -> bool {
        let known = response
            .body()
            .size_hint()
            .exact()
            .is_some_and(|size| size >= 1024);
        let kind = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        known
            && !response.headers().contains_key(CONTENT_ENCODING)
            && (kind.starts_with("application/json") || kind.starts_with("text/html"))
    }
}

async fn protect(secure: bool, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let signing_in = path.starts_with("/oauth/") || path.starts_with("/auth/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| {
        // A route that needs another value has set it.
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    };
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    // Somebody's mail, unless its route knows better. What says nothing the
    // edge keeps by the end of its address, for everybody who asks for it.
    set(CACHE_CONTROL, "no-store");
    // Addresses of ours can carry codes, and a link in mail is nobody's
    // business either.
    set(REFERRER_POLICY, "no-referrer");
    set(
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
    // Other sites get no hold of the app's windows, while Google's and
    // Microsoft's sign-in windows may be opened by it. An agent's site opens
    // the consent page in a window and waits for it to come back, which any
    // policy on the way, redirects included, would cut off for good.
    set(
        HeaderName::from_static("cross-origin-opener-policy"),
        if signing_in {
            "unsafe-none"
        } else {
            "same-origin-allow-popups"
        },
    );
    set(
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=(), payment=(), usb=(), \
         publickey-credentials-get=(self), publickey-credentials-create=(self)",
    );
    if secure {
        set(STRICT_TRANSPORT_SECURITY, "max-age=63072000");
    }
    response
}

/// One line per request that went wrong or was slow, and at `debug` for every
/// other. The route, never the address: that can hold codes and names.
async fn log(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned());
    let start = Instant::now();
    let response = next.run(request).await;
    let (status, ms) = (response.status(), start.elapsed().as_millis() as u64);
    let route = route.as_deref().unwrap_or("web");
    // "Not ready" is an answer to whoever watches, not an error to somebody.
    if status.is_server_error() && route != "/readyz" {
        metrics::server_error();
    }
    if status.is_server_error() && status != StatusCode::SERVICE_UNAVAILABLE {
        tracing::error!(%method, route, status = status.as_u16(), ms, "request failed");
    } else if ms > 5_000 {
        tracing::warn!(%method, route, status = status.as_u16(), ms, "slow request");
    } else {
        tracing::debug!(%method, route, status = status.as_u16(), ms, "request");
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Json;
    use axum::body::{Body, to_bytes};
    use axum::routing::get;
    use futures::stream;
    use http::header::ACCEPT_ENCODING;
    use tower::ServiceExt;

    fn app() -> Router {
        let routes = Router::new()
            .route("/json", get(|| async { Json("mail ".repeat(2000)) }))
            .route(
                "/stream",
                get(|| async {
                    let parts = ["  ", "{}"].map(|p| Ok::<_, std::io::Error>(p.repeat(2000)));
                    Response::builder()
                        .header(CONTENT_TYPE, "application/json")
                        .body(Body::from_stream(stream::iter(parts)))
                        .unwrap()
                }),
            )
            .route("/oauth/authorize", get(|| async { "" }))
            .route(
                "/own",
                get(|| async { ([(REFERRER_POLICY, "origin")], "") }),
            )
            .route(
                "/kept",
                get(|| async { ([(CACHE_CONTROL, "max-age=300")], "") }),
            )
            .route(
                "/panic",
                get(|| async {
                    if VERY_TRUE {
                        panic!("a bug");
                    }
                }),
            );
        layers(routes, &"https://envelope.example.com".parse().unwrap())
    }
    const VERY_TRUE: bool = true;

    async fn ask(path: &str) -> Response {
        let request = Request::builder()
            .uri(path)
            .header(ACCEPT_ENCODING, "br, gzip")
            .body(Body::empty())
            .unwrap();
        app().oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn whole_answers_are_compressed_and_streams_are_not() {
        let r = ask("/json").await;
        assert!(r.headers().contains_key(CONTENT_ENCODING));
        assert!(to_bytes(r.into_body(), 1 << 20).await.unwrap().len() < 1000);
        let r = ask("/stream").await;
        assert!(!r.headers().contains_key(CONTENT_ENCODING));
        assert_eq!(to_bytes(r.into_body(), 1 << 20).await.unwrap().len(), 8000);
    }

    #[tokio::test]
    async fn every_answer_carries_the_headers() {
        for path in ["/json", "/oauth/authorize", "/panic", "/nowhere"] {
            let r = ask(path).await;
            assert_eq!(r.headers()[X_CONTENT_TYPE_OPTIONS], "nosniff", "{path}");
            assert_eq!(r.headers()[REFERRER_POLICY], "no-referrer", "{path}");
            assert!(
                r.headers().contains_key(STRICT_TRANSPORT_SECURITY),
                "{path}"
            );
        }
        assert_eq!(ask("/own").await.headers()[REFERRER_POLICY], "origin");
        assert_eq!(
            ask("/panic").await.status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[tokio::test]
    async fn an_answer_is_kept_nowhere_unless_its_route_says_so() {
        for path in ["/json", "/panic", "/nowhere", "/assets/gone.js"] {
            let r = ask(path).await;
            assert_eq!(r.headers()[CACHE_CONTROL], "no-store", "{path}");
        }
        assert_eq!(ask("/kept").await.headers()[CACHE_CONTROL], "max-age=300");
    }

    #[tokio::test]
    async fn an_agents_window_can_come_back_from_the_consent_page() {
        let policy = "cross-origin-opener-policy";
        assert_eq!(
            ask("/oauth/authorize").await.headers()[policy],
            "unsafe-none"
        );
        assert_eq!(
            ask("/json").await.headers()[policy],
            "same-origin-allow-popups"
        );
    }
}
