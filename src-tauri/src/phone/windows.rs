//! There is one window, and somebody looks at it or not.

use std::sync::LazyLock;
use std::time::Duration;

use tauri::AppHandle;
use tokio::sync::watch;

static IN_FRONT: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);

pub fn looked_at(yes: bool) {
    IN_FRONT.send_replace(yes);
}

/// Whether somebody looks at Envelope.
pub fn in_front(_: &AppHandle) -> bool {
    *IN_FRONT.borrow()
}

/// Waits a moment for somebody who is on their way back to it. A phone may
/// keep it from the network until then.
pub async fn until_in_front() {
    let mut in_front = IN_FRONT.subscribe();
    let back = in_front.wait_for(|yes| *yes);
    let _ = tokio::time::timeout(Duration::from_secs(3), back).await;
}

/// The same, on a phone.
pub fn main_in_front(app: &AppHandle) -> bool {
    in_front(app)
}

pub fn main_shown(app: &AppHandle) -> bool {
    in_front(app)
}

/// Puts away the page of the browser that somebody is done with.
pub fn to_front(app: &AppHandle) {
    envelope_phone::phone(app).leave();
}

/// A phone has none.
pub async fn close_others(_: &AppHandle) {}
