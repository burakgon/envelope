//! What WebKit draws with: the graphics card, wherever that works.
//!
//! With NVIDIA's own driver it did not, and Envelope had the processor paint
//! every frame there: nine a second for a newsletter in a window as large as a
//! 4K screen. Two things are in the way with it:
//!
//! - GTK 3 paints a window from shared memory until WebKit's first picture
//!   from the card arrives, and goes over to the card in the middle of that
//!   frame. By then the driver has agreed on explicit sync for the window, so
//!   the compositor takes no shared memory for it any more and ends the
//!   connection ("Error 71 (Protocol error)"). A window that is painted
//!   through GL from its first frame on never gets there. WebKit sees to that
//!   itself since October 2026 (48b35bda4), the one in the AppImage does not.
//! - The WebKit of Debian and Ubuntu, which is in the AppImage, leaves the
//!   card alone with this driver unless it is told not to.
//!
//! Should it fail on a computer all the same, the next start does without.
//! `WEBKIT_DISABLE_COMPOSITING_MODE=1` keeps WebKit from it for good.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::here::Paths;

/// Has WebKit paint with the processor.
const PROCESSOR: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
/// Has the WebKit of Debian and Ubuntu use the card with NVIDIA's driver too.
const CARD: &str = "WEBKIT_FORCE_DMABUF_RENDERER";

/// The first driver with explicit sync: before, windows on Wayland flickered.
const FIRST_DRIVER: u32 = 555;
/// How long a window is on screen until the card has shown that it works.
const WORKS_AFTER: Duration = Duration::from_secs(5);

/// Drawing with the card where it might fail: this start is a try.
struct Try {
    /// A file that is there from the first window on until it works.
    mark: PathBuf,
    /// What is tried, which is in the file: this Envelope with this driver.
    what: String,
    begun: AtomicBool,
    failed: AtomicBool,
}

static TRY: OnceLock<Try> = OnceLock::new();
/// The variables for WebKit as they were before.
static BEFORE: OnceLock<[(&str, Option<String>); 2]> = OnceLock::new();

/// Decides what this Envelope draws with. WebKit is told by variables, so this
/// comes before any other thread is started.
pub fn choose(paths: &Paths) {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // Other drivers are WebKit's to judge. Only a person says "0"; a "1" is
    // also what an Envelope before 0.8.0 leaves to the one that it starts after
    // an update.
    let there = ["/sys/module/nvidia/version", "/proc/driver/nvidia/version"];
    if !there
        .iter()
        .any(|file| std::fs::exists(file).is_ok_and(|is| is))
        || env(PROCESSOR).is_some_and(|v| v == "0")
    {
        return;
    }
    let driver = std::fs::read_to_string(there[0]).unwrap_or_default();
    let driver = driver.trim();
    let what = format!("{} {driver}", env!("CARGO_PKG_VERSION"));
    let mark = paths.data.join("graphics-card");
    let failed = std::fs::read_to_string(&mark).is_ok_and(|tried| tried == what);
    let card = !failed && draws_with_card(driver, env);
    let _ = BEFORE.set([(PROCESSOR, env(PROCESSOR)), (CARD, env(CARD))]);
    // SAFETY: no other thread is there yet.
    unsafe {
        std::env::set_var(PROCESSOR, if card { "0" } else { "1" });
        std::env::set_var(CARD, if card { "1" } else { "0" });
    }
    tracing::info!(driver, card, failed, "an NVIDIA graphics card");
    if card {
        let _ = TRY.set(Try {
            mark,
            what,
            begun: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        });
    }
}

/// Whether this driver can draw the windows: on Wayland, as X11 has no part in
/// what makes it work.
fn draws_with_card(driver: &str, env: impl Fn(&str) -> Option<String>) -> bool {
    let number = driver.split('.').next().and_then(|n| n.parse::<u32>().ok());
    // GTK takes the first of its backends that it can, which is Wayland.
    let wayland = env("WAYLAND_DISPLAY").is_some()
        && env("GDK_BACKEND").is_none_or(|b| matches!(b.split(',').next(), Some("wayland" | "*")));
    wayland && number.is_some_and(|n| n >= FIRST_DRIVER)
}

/// The variables for WebKit as programs that Envelope starts should have them:
/// as they were.
pub fn for_others() -> impl Iterator<Item = (String, Option<String>)> {
    let before = BEFORE.get().into_iter().flatten();
    before.map(|(name, value)| ((*name).to_owned(), value.clone()))
}

/// A window was made, and not shown yet: it is painted through GL from its
/// first frame on.
pub fn window_made(window: &tauri::WebviewWindow) {
    use gtk::prelude::*;
    use webkit2gtk::WebViewExt;
    if TRY.get().is_none() {
        return;
    }
    /// GDK paints a window through GL once a context for it was made.
    fn through_gl(window: &gtk::ApplicationWindow) {
        if let Some(Err(e)) = window.window().map(|w| w.create_gl_context()) {
            tracing::warn!("the graphics card cannot paint the window: {e}");
        }
    }
    if let Ok(window) = window.gtk_window() {
        if window.is_realized() {
            through_gl(&window);
        }
        window.connect_realize(through_gl);
    }
    let _ = window.with_webview(|view| {
        view.inner().connect_web_process_terminated(|_, reason| {
            tracing::warn!("the page has ended: {reason:?}");
            if let Some(this) = TRY.get() {
                this.failed.store(true, Ordering::Relaxed);
            }
        });
    });
}

/// A window comes on screen.
pub fn window_shown() {
    let Some(this) = TRY.get() else { return };
    if this.begun.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Err(e) = std::fs::write(&this.mark, &this.what) {
        tracing::debug!("no mark of the graphics card being tried: {e}");
    }
    tauri::async_runtime::spawn(async {
        tokio::time::sleep(WORKS_AFTER).await;
        works();
    });
}

/// Nothing has gone wrong: some time has passed, or Envelope is being quit.
pub fn works() {
    if let Some(this) = TRY.get()
        && this.begun.load(Ordering::Relaxed)
        && !this.failed.load(Ordering::Relaxed)
    {
        let _ = std::fs::remove_file(&this.mark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_draws_on_wayland_with_a_driver_that_syncs() {
        let with = |driver: &str, vars: &[(&str, &str)]| {
            draws_with_card(driver, |name| {
                let var = vars.iter().find(|(n, _)| *n == name);
                var.map(|(_, v)| v.to_string())
            })
        };
        let wayland = ("WAYLAND_DISPLAY", "wayland-0");
        assert!(with("620.85.02", &[wayland]));
        assert!(with("555.42", &[wayland, ("GDK_BACKEND", "wayland,x11")]));
        assert!(!with("550.163.01", &[wayland]));
        assert!(!with("", &[wayland]));
        assert!(!with("620.85.02", &[("DISPLAY", ":0")]));
        assert!(!with("620.85.02", &[wayland, ("GDK_BACKEND", "x11")]));
    }
}
