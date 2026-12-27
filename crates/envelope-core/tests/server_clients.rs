//! On a server, every engine signs in with the server's own OAuth clients. A
//! test of its own: they are set once for the whole process.

use envelope_core::oauth::{self, ClientConfig, Provider};

#[test]
fn engines_use_the_servers_clients_and_do_not_write_down_the_secret() {
    oauth::set_clients(
        None,
        Some(ClientConfig {
            client_id: "web-client".into(),
            client_secret: Some("made-up-secret".into()),
            tenant: None,
        }),
    );
    let begin = |provider: Provider| {
        let redirect = "https://envelope.example.com/connect/callback";
        oauth::begin(provider, provider.client(), redirect, None, false)
    };

    let sign_in = begin(Provider::Microsoft).unwrap();
    assert!(sign_in.url.contains("client_id=web-client"));
    assert!(
        sign_in
            .url
            .contains("redirect_uri=https%3A%2F%2Fenvelope.example.com%2Fconnect%2Fcallback")
    );
    // Neither the browser nor whoever keeps the sign-in gets the secret.
    let written = serde_json::to_string(&sign_in).unwrap();
    assert!(!written.contains("made-up-secret"), "{written}");

    // Without a client of the server there is none.
    assert!(Provider::Google.client().client_id.is_empty());
    assert!(begin(Provider::Google).is_err());
}
