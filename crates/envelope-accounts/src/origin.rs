//! Requests that change something must come from our own pages. The session's
//! cookie is sent along whoever asks, so it cannot tell by itself.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::response::{IntoResponse, Response};
use envelope_cloud::Error;
use http::header::{AUTHORIZATION, ORIGIN, UPGRADE};
use http::{HeaderMap, Method, Request};
use tower::{Layer, Service};
use url::Url;

/// A layer for every router whose requests may carry the session's cookie.
///
/// Unsafe methods, and requests that open a WebSocket, need `Sec-Fetch-Site:
/// same-origin`, which only a browser writes, or where that is absent an
/// `Origin` that is ours. Requests with an `Authorization` header pass: no
/// other site can add one without being let in first, and `Directory::who`
/// then looks at nothing else.
#[derive(Clone)]
pub struct SameOrigin {
    origin: Arc<str>,
}

impl SameOrigin {
    pub fn new(public_url: &Url) -> SameOrigin {
        SameOrigin {
            origin: public_url.origin().ascii_serialization().into(),
        }
    }

    fn allows(&self, method: &Method, headers: &HeaderMap) -> bool {
        // A WebSocket begins as a GET, and then says and hears everything.
        let changes = !method.is_safe() || headers.contains_key(UPGRADE);
        if !changes || headers.contains_key(AUTHORIZATION) {
            return true;
        }
        match headers.get("sec-fetch-site") {
            Some(site) => site == "same-origin",
            None => headers
                .get(ORIGIN)
                .is_some_and(|origin| origin.as_bytes() == self.origin.as_bytes()),
        }
    }
}

impl<S> Layer<S> for SameOrigin {
    type Service = SameOriginService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        SameOriginService {
            rule: self.clone(),
            inner,
        }
    }
}

/// What [`SameOrigin`] puts around a service.
#[derive(Clone)]
pub struct SameOriginService<S> {
    rule: SameOrigin,
    inner: S,
}

impl<S, B> Service<Request<B>> for SameOriginService<S>
where
    S: Service<Request<B>, Response = Response>,
    S::Future: Unpin,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Answer<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        if self.rule.allows(request.method(), request.headers()) {
            return Answer::Asked(self.inner.call(request));
        }
        tracing::warn!(method = %request.method(), "refused a request from another site");
        Answer::Refused(Some(
            Error::Forbidden("This request did not come from Envelope.".into()).into_response(),
        ))
    }
}

/// The answer of a service, or our refusal.
pub enum Answer<F> {
    Asked(F),
    Refused(Option<Response>),
}

impl<F, E> Future for Answer<F>
where
    F: Future<Output = Result<Response, E>> + Unpin,
{
    type Output = Result<Response, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.get_mut() {
            Answer::Asked(answer) => Pin::new(answer).poll(cx),
            Answer::Refused(response) => {
                Poll::Ready(Ok(response.take().expect("polled after it was done")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_pages_change_things() {
        let rule = SameOrigin::new(&"https://envelope.example.com/".parse().unwrap());
        let ask = |method: Method, headers: &[(&'static str, &'static str)]| {
            let headers = headers
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect();
            rule.allows(&method, &headers)
        };
        let ours = ("origin", "https://envelope.example.com");
        assert!(ask(Method::GET, &[("sec-fetch-site", "cross-site")]));
        assert!(ask(Method::POST, &[("sec-fetch-site", "same-origin")]));
        assert!(ask(Method::DELETE, &[ours]));
        assert!(ask(Method::POST, &[("authorization", "Bearer x")]));

        assert!(!ask(Method::POST, &[]));
        for site in ["cross-site", "same-site", "none", ""] {
            // The browser's word is above the header a page can influence.
            assert!(!ask(Method::POST, &[("sec-fetch-site", site), ours]));
        }
        // A WebSocket, which begins as a GET.
        let socket = ("upgrade", "websocket");
        assert!(ask(Method::GET, &[socket, ours]));
        assert!(ask(Method::GET, &[socket, ("authorization", "Bearer x")]));
        assert!(!ask(Method::GET, &[socket]));
        assert!(!ask(
            Method::GET,
            &[socket, ("origin", "https://evil.example")]
        ));
        assert!(!ask(
            Method::GET,
            &[socket, ("sec-fetch-site", "same-site")]
        ));
        for origin in [
            "null",
            "https://envelope.example.com.evil.example",
            "http://envelope.example.com",
            "https://envelope.example.com:8443",
            "https://example.com",
        ] {
            assert!(!ask(Method::PATCH, &[("origin", origin)]), "{origin}");
        }
    }
}
