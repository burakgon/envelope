//! The frame of the windows, and quitting.

use std::sync::OnceLock;

use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationTerminateReply, NSBackingStoreType, NSEvent, NSView, NSWindow,
    NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use tauri::utils::TitleBarStyle;
use tauri::{AppHandle, LogicalPosition, Manager, WebviewWindow, WebviewWindowBuilder, Wry};

use super::APP;
use crate::windows;

/// The strip at the top that the page leaves to the lights
/// (`src/look/roof.ts`), and what is below it until the next thing begins.
const STRIP: f64 = 34.0;
/// The first light: as far from the left as they all are from the top.
const FROM_LEFT: f64 = 11.0;

pub fn frame<'a, M: Manager<Wry>>(
    window: WebviewWindowBuilder<'a, Wry, M>,
) -> WebviewWindowBuilder<'a, Wry, M> {
    window
        .decorations(true)
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(lights())
}

/// Where the lights go, for them to be in the middle of the strip. What is
/// asked for is how much higher than a light their own strip is, and how high
/// they lie in that differs from one macOS to the next. So it is looked up in
/// a window that nobody sees.
fn lights() -> LogicalPosition<f64> {
    static HIGH: OnceLock<f64> = OnceLock::new();
    let high = HIGH.get_or_init(|| {
        let measured = MainThreadMarker::new().and_then(|main| {
            let mask = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
            let size = NSRect::new(NSPoint::ZERO, NSSize::new(200.0, 200.0));
            let store = NSBackingStoreType::Buffered;
            // SAFETY: made as every window is, and let go of here and nowhere
            // else.
            let window = unsafe {
                let window = NSWindow::alloc(main);
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                    window, size, mask, store, true,
                );
                window.setReleasedWhenClosed(false);
                window
            };
            Some(
                window
                    .standardWindowButton(NSWindowButton::CloseButton)?
                    .frame(),
            )
        });
        let light =
            measured.unwrap_or(NSRect::new(NSPoint::new(7.0, 6.0), NSSize::new(14.0, 16.0)));
        STRIP / 2.0 + light.origin.y - light.size.height / 2.0
    });
    LogicalPosition::new(FROM_LEFT, *high)
}

/// A window that is behind others can be dragged by its strip, as by a title
/// bar. A click on anything else only brings it to the front: nobody wants to
/// archive a letter with that.
pub fn strip_takes_the_first_click(window: &WebviewWindow) {
    let changed = window.with_webview(|webview| {
        type Accepts = unsafe extern "C-unwind" fn(&NSView, Sel, Option<&NSEvent>) -> Bool;
        // SAFETY: the web view of the window is there, and this runs on the
        // main thread. wry's class answers `acceptsFirstMouse:` itself, so it
        // is its answer that is replaced, by one of the same type.
        unsafe {
            let view = &*webview.inner().cast::<AnyObject>();
            if let Some(answer) = view.class().instance_method(sel!(acceptsFirstMouse:)) {
                answer.set_implementation(std::mem::transmute::<Accepts, Imp>(accepts));
            }
        }
    });
    if let Err(e) = changed {
        tracing::warn!("a window behind others cannot be dragged: {e}");
    }
}

unsafe extern "C-unwind" fn accepts(view: &NSView, _: Sel, event: Option<&NSEvent>) -> Bool {
    let from_top = event.map(|event| {
        let at = view.convertPoint_fromView(event.locationInWindow(), None);
        match view.isFlipped() {
            true => at.y,
            false => view.bounds().size.height - at.y,
        }
    });
    Bool::new(from_top.is_some_and(|y| y < STRIP))
}

/// Has Envelope be asked before it is quit from the Dock, or as the computer is
/// shut down: the windows of their own save what is being written in them.
pub fn waits_to_quit(app: &AppHandle) {
    let _ = APP.set(app.clone());
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let application = NSApplication::sharedApplication(main);
    let Some(delegate) = application.delegate() else {
        return;
    };
    type MayQuit =
        unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply;
    // SAFETY: the class of the delegate is tao's, which leaves this question
    // unanswered; the answer is of the type that AppKit declares for it.
    unsafe {
        let object = &*(&raw const *delegate).cast::<AnyObject>();
        objc2::ffi::class_addMethod(
            (&raw const *object.class()).cast_mut(),
            sel!(applicationShouldTerminate:),
            std::mem::transmute::<MayQuit, Imp>(may_quit),
            c"Q@:@".as_ptr(),
        );
    }
    // AppKit looks at what it answers as it is set.
    application.setDelegate(Some(&delegate));
}

unsafe extern "C-unwind" fn may_quit(
    _: &AnyObject,
    _: Sel,
    _: &NSApplication,
) -> NSApplicationTerminateReply {
    let Some(app) = APP.get().filter(|app| !windows::others(app).is_empty()) else {
        return NSApplicationTerminateReply::TerminateNow;
    };
    tauri::async_runtime::spawn(async move {
        windows::close_others(app).await;
        let _ = app.run_on_main_thread(|| {
            if let Some(main) = MainThreadMarker::new() {
                NSApplication::sharedApplication(main).replyToApplicationShouldTerminate(true);
            }
        });
    });
    NSApplicationTerminateReply::TerminateLater
}
