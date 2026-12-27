//! On a server nothing leads back into its own network, not even an answer
//! of Google's.

use std::sync::Arc;

use envelope_google::{ClientConfig, GoogleClient, RetryPolicy, StaticToken};
use envelope_net::testing::{Trap, redirect, stopped_by_guard};
use envelope_net::{Reach, set_reach};

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        let elsewhere = redirect(307, format!("{origin}/")).await;
        for origin in [&origin, &elsewhere] {
            let config = ClientConfig {
                retry: RetryPolicy {
                    max_retries: 0,
                    ..RetryPolicy::default()
                },
                ..ClientConfig::with_api_root(origin)
            };
            let client = GoogleClient::with_config(Arc::new(StaticToken::new("token")), config);
            let error = client.unwrap().gmail_profile().await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
        }
    }
    trap.assert_untouched();
}
