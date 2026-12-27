//! `/healthz`: the process answers. `/readyz`: so does what it needs; a
//! deployment goes on or back by it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use envelope_accounts::Accounts;
use http::StatusCode;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use tokio::sync::Mutex;

/// An answer holds this long: anybody may ask, and asking costs requests.
const HOLDS: Duration = Duration::from_secs(5);
const PATIENCE: Duration = Duration::from_secs(4);

struct Ready {
    accounts: Accounts,
    store: Arc<dyn ObjectStore>,
    last: Mutex<Option<(Instant, bool)>>,
}

pub fn router(accounts: Accounts, store: Arc<dyn ObjectStore>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok\n" }))
        .route("/readyz", get(ready))
        .with_state(Arc::new(Ready {
            accounts,
            store,
            last: Mutex::new(None),
        }))
}

async fn ready(State(ready): State<Arc<Ready>>) -> (StatusCode, &'static str) {
    let mut last = ready.last.lock().await;
    let good = match *last {
        Some((at, good)) if at.elapsed() < HOLDS => good,
        _ => {
            let good = check(&ready).await;
            *last = Some((Instant::now(), good));
            good
        }
    };
    if good {
        (StatusCode::OK, "ready\n")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "not ready\n")
    }
}

async fn check(ready: &Ready) -> bool {
    let store = async {
        match ready.store.head(&Path::from("ready")).await {
            // Nobody puts it there: that the store says so is the answer.
            Ok(_) | Err(object_store::Error::NotFound { .. }) => true,
            Err(e) => {
                tracing::warn!(error = %e, "the store does not answer");
                false
            }
        }
    };
    let accounts = async {
        match ready.accounts.ready().await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = ?e, "the accounts' database does not answer");
                false
            }
        }
    };
    tokio::time::timeout(PATIENCE, async { tokio::join!(store, accounts) })
        .await
        .is_ok_and(|(store, accounts)| store && accounts)
}
