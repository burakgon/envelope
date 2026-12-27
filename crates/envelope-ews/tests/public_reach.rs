//! On a server, Exchange servers are found through addresses that strangers
//! typed and through what other servers say: none of it must lead back into
//! its own network.

use std::sync::atomic::{AtomicU32, Ordering};

use envelope_ews::{
    Auth, Autodiscover, AutodiscoverEndpoint, DeleteType, DistinguishedFolder, EwsClient,
    FolderTraversal, ItemId, RetryPolicy, Url,
};
use envelope_net::testing::{Trap, exempt, redirect, stopped_by_guard};
use envelope_net::{Reach, answer_limit, set_reach};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::any};

#[tokio::test]
async fn never_into_the_servers_own_network() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        for auth in [Auth::basic("jane", "secret"), Auth::ntlm("jane", "secret")] {
            for careless in [false, true] {
                let client = |origin: &str| {
                    EwsClient::builder(format!("{origin}/EWS/Exchange.asmx"), auth.clone())
                        .allow_insecure_http(true)
                        .accept_invalid_certs(careless)
                        .retry_policy(RetryPolicy::none())
                        .build()
                        .unwrap()
                };
                let delete = async |client: EwsClient| {
                    let items = [ItemId::new("a")];
                    client.delete_items(&items, DeleteType::HardDelete).await
                };
                let error = delete(client(&origin)).await.unwrap_err();
                assert!(stopped_by_guard(&error), "{origin}: {error:?}");
                // Redirects are not followed here.
                let elsewhere = redirect(307, format!("{origin}/EWS/Exchange.asmx")).await;
                assert!(delete(client(&elsewhere)).await.is_err(), "{origin}");
            }
        }
        find(&origin).await;
        find(&redirect(302, format!("{origin}/")).await).await;
    }
    trap.assert_untouched();
}

/// Looks for the server of a mailbox in every way there is, and fails.
async fn find(origin: &str) {
    let url = Url::parse(&format!("{origin}/autodiscover/autodiscover.xml")).unwrap();
    for endpoint in [
        AutodiscoverEndpoint::Pox(url.clone()),
        AutodiscoverEndpoint::HttpRedirect(url.clone()),
        AutodiscoverEndpoint::Json(url.clone()),
    ] {
        let finder = Autodiscover::new(Auth::basic("jane", "secret")).unwrap();
        // Why is lost on the way here; that nobody connected is not.
        let found = finder
            .discover_with("jane@example.com", |_| vec![endpoint.clone()])
            .await;
        assert!(found.is_err(), "{endpoint:?}: {found:?}");
    }
}

/// A server that always has one more folder, with a name of forty megabytes.
#[tokio::test]
async fn a_list_of_folders_has_an_end() {
    set_reach(Reach::Public);
    let server = MockServer::start().await;
    exempt(*server.address());
    let asked = AtomicU32::new(0);
    let name = "a".repeat(40_000_000);
    let page = move |_: &Request| {
        let next = asked.fetch_add(1, Ordering::Relaxed) + 1;
        ResponseTemplate::new(200).set_body_string(format!(
            r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><m:FindFolderResponse xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types"><m:ResponseMessages><m:FindFolderResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:RootFolder IndexedPagingOffset="{next}" TotalItemsInView="4000000000" IncludesLastItemInRange="false"><t:Folders><t:Folder><t:FolderId Id="{next}" ChangeKey="a"/><t:DisplayName>{name}</t:DisplayName></t:Folder></t:Folders></m:RootFolder></m:FindFolderResponseMessage></m:ResponseMessages></m:FindFolderResponse></s:Body></s:Envelope>"#
        ))
    };
    Mock::given(any()).respond_with(page).mount(&server).await;
    let client = EwsClient::builder(server.uri(), Auth::basic("jane", "secret"))
        .allow_insecure_http(true)
        .build()
        .unwrap();
    let root = DistinguishedFolder::MsgFolderRoot;
    let error = client
        .find_folders(root, FolderTraversal::Deep)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("too long"), "{error}");
    let asked = server.received_requests().await.unwrap().len();
    assert_eq!(asked, answer_limit() / 40_000_000 + 1);
}
