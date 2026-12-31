//! There is one window, and somebody looks at it or not.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::AppHandle;

static IN_FRONT: AtomicBool = AtomicBool::new(false);

pub fn looked_at(yes: bool) {
    IN_FRONT.store(yes, Ordering::SeqCst);
}

/// Whether somebody looks at Envelope.
pub fn in_front(_: &AppHandle) -> bool {
    IN_FRONT.load(Ordering::SeqCst)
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
