//! How Android starts Envelope: what `tauri::mobile_entry_point` makes of
//! [`run`](super::run), but for one thing.

/// wry without its part in the closing of a window. The thread of that window
/// waits there for what only it can do: for ever, if much is said to the page
/// at that moment (tauri-apps/wry#2023), and Envelope stays on the screen,
/// frozen. But it ends with its window, so nothing of the page has to be put
/// away.
mod wry {
    pub use tauri::wry::android_setup;

    pub mod prelude {
        pub use tauri::wry::prelude::*;

        #[allow(non_snake_case)]
        pub fn onWebviewDestroy(_: JNIEnv, _: JClass, _: JObject, _: JString) {}
    }
}

fn start() {
    tauri::android_binding!(
        io_github_burakgon,
        envelope,
        start,
        crate::system::start::wry
    );
    if std::panic::catch_unwind(super::run).is_err() {
        std::process::abort();
    }
}
