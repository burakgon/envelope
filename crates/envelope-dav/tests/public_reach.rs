//! On a server, calendar and contacts servers are addresses that strangers
//! typed: they must not lead back into its own network.

use envelope_dav::{Auth, DavClient, DavError, ServiceType};
use envelope_net::testing::{Trap, exempt, redirect, stopped_by_guard};
use envelope_net::{Reach, set_reach};
use support::{MockServer, Reply};

mod support;

fn client(origin: &str, accept_invalid_certs: bool) -> DavClient {
    DavClient::builder(origin)
        .auth(Auth::basic("jane", "secret"))
        .accept_invalid_certs(accept_invalid_certs)
        .build()
        .expect("client")
}

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        let elsewhere = redirect(307, format!("{origin}/dav/")).await;
        for origin in [&origin, &elsewhere] {
            for careless in [false, true] {
                let client = client(origin, careless);
                for service in [ServiceType::CalDav, ServiceType::CardDav] {
                    let error = client.discover(service).await.unwrap_err();
                    assert!(stopped_by_guard(&error), "{origin}: {error:?}");
                }
                let error = client.get("/calendar/event.ics").await.unwrap_err();
                assert!(stopped_by_guard(&error), "{origin}: {error:?}");
                // A server's answer can name any address as well. One without encryption is not
                // even tried when the server's own has it.
                let url = format!("{}/x.ics", trap.origins("http")[0]);
                let error = client.delete(&url, None).await.unwrap_err();
                let untried =
                    origin.starts_with("https") && matches!(&error, DavError::InvalidUrl { .. });
                assert!(untried || stopped_by_guard(&error), "{origin}: {error:?}");
            }
        }
    }
    trap.assert_untouched();
}

/// A few megabytes that would become gigabytes of elements.
#[tokio::test]
async fn answers_of_nothing_but_elements_are_refused() {
    set_reach(Reach::Public);
    let answer = format!(
        "<d:multistatus xmlns:d=\"DAV:\">{}</d:multistatus>",
        "<a/>".repeat(3_000_000)
    );
    let server = MockServer::start(move |_| Reply::multistatus(answer.clone())).await;
    exempt(server.addr);
    let client = client(&server.origin(), false);
    let error = client.get_etag("/event.ics").await.unwrap_err();
    assert!(
        matches!(&error, DavError::Xml(text) if text.contains("too many elements")),
        "{error:?}"
    );
}
