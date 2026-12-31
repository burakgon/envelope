//! How smoothly a page moves: as many pictures a second as the screen shows.
//!
//! WebKit keeps every page to about 60 of them, also on a screen that shows
//! twice as many. That is a setting, which Safari has among those for
//! developers. An app has none for it, so it is asked for here by its name.
//! Where there is none of that name, all stays as it was.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSString};
use tauri::WebviewWindow;

/// What the setting is called, and maybe something behind it.
const LIMIT: &str = "PreferPageRenderingUpdatesNear60FPS";

/// A window was made, and is not shown yet.
pub fn window_made(window: &WebviewWindow) {
    let changed = window.with_webview(|webview| {
        // SAFETY: the web view is there, and this runs on the main thread.
        let found = unsafe { no_limit(&*webview.inner().cast::<AnyObject>()) };
        if !found {
            tracing::debug!("this WebKit has no limit to turn off");
        }
    });
    if let Err(e) = changed {
        tracing::warn!("a window keeps to 60 pictures a second: {e}");
    }
}

/// Whether there was one.
///
/// # Safety
/// `view` has to be a `WKWebView`, and this the main thread.
unsafe fn no_limit(view: &AnyObject) -> bool {
    let kind = class!(WKPreferences);
    let there = kind.metaclass().responds_to(sel!(_features))
        && kind.responds_to(sel!(_setEnabled:forFeature:));
    if !there {
        return false;
    }
    // SAFETY: both methods are there, and of the types that WebKit declares
    // for them (WKPreferencesPrivate.h). A web view has a configuration, and
    // that has the preferences the view goes by.
    unsafe {
        let configuration: Retained<AnyObject> = msg_send![view, configuration];
        let preferences: Retained<AnyObject> = msg_send![&configuration, preferences];
        let features: Retained<NSArray<AnyObject>> = msg_send![kind, _features];
        for feature in &features {
            if !feature.class().responds_to(sel!(key)) {
                return false;
            }
            let key: Option<Retained<NSString>> = msg_send![&feature, key];
            if key.is_some_and(|key| key.to_string().starts_with(LIMIT)) {
                let _: () = msg_send![&preferences, _setEnabled: false, forFeature: &*feature];
                return true;
            }
        }
    }
    false
}
