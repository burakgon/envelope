//! On a server the address of an AI provider is one that a stranger typed:
//! it must not lead back into its own network.

use envelope_ai::{AiClient, ChatMessage, ChatRequest, ProviderConfig, ProviderKind};
use envelope_net::testing::{Trap, redirect, stopped_by_guard};
use envelope_net::{Reach, set_reach};

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        for kind in [
            ProviderKind::OpenAiCompatible,
            ProviderKind::Anthropic,
            ProviderKind::Gemini,
        ] {
            let config = ProviderConfig::new(kind, format!("{origin}/v1"), Some("key".into()), "m");
            let client = AiClient::new(config).unwrap();
            let error = client.list_models().await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
            let hello = ChatRequest::new(vec![ChatMessage::user("Hello")]);
            let error = client.chat(hello).await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
        }
        // Redirects to another host are not followed, nor does another port
        // of the same one get past the guard.
        let elsewhere = redirect(307, format!("{origin}/v1/models")).await;
        let kind = ProviderKind::OpenAiCompatible;
        let config = ProviderConfig::new(kind, format!("{elsewhere}/v1"), None, "m");
        let client = AiClient::new(config).unwrap();
        assert!(client.list_models().await.is_err(), "{origin}");
    }
    trap.assert_untouched();
}
