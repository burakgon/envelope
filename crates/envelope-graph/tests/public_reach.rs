//! On a server nothing leads back into its own network, not even an answer
//! of Microsoft's.

use std::sync::Arc;

use envelope_graph::{GraphClient, GraphRequest, RetryPolicy, StaticToken};
use envelope_net::testing::{Trap, redirect, stopped_by_guard};
use envelope_net::{Reach, set_reach};

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        let elsewhere = redirect(307, format!("{origin}/v1.0/me")).await;
        for origin in [&origin, &elsewhere] {
            let client = GraphClient::builder(Arc::new(StaticToken::new("token")))
                .base_url(format!("{origin}/v1.0"))
                .retry_policy(RetryPolicy {
                    max_retries: 0,
                    ..RetryPolicy::default()
                })
                .build()
                .unwrap();
            let error = client.me().await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
            // Pages and changes come with the address of the next ones.
            let next = GraphRequest::link(reqwest::Method::GET, format!("{origin}/v1.0/next"));
            let error = client.execute(&next).await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
        }
    }
    trap.assert_untouched();
}
