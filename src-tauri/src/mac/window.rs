//! The frame of the windows, and quitting.

use std::sync::OnceLock;

use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidChangeScreenParametersNotification, NSApplicationTerminateReply,
    NSBackingStoreType, NSEvent, NSScreen, NSView, NSWindow, NSWindowButton,
    NSWindowDidExitFullScreenNotification, NSWindowDidMoveNotification, NSWindowStyleMask,
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString, ns_string,
};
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

/// macOS remembers where the main window is and how large, as it does for every
/// other app. It knows what a full screen is, and what to do once a display
/// isn't there any more.
pub fn keeps_its_place(window: &WebviewWindow) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Ok(window) = window.ns_window() else {
        return;
    };
    // SAFETY: the window is there, and this is the main thread.
    let window = unsafe { &*window.cast::<NSWindow>() };
    let name = ns_string!("main");
    // One that was let go of may still be there, and only one can have the name.
    for other in NSApplication::sharedApplication(main).windows() {
        if other.frameAutosaveName().isEqualToString(name) {
            other.setFrameAutosaveName(&NSString::new());
        }
    }
    if !window.setFrameUsingName(name) {
        window.center();
    }
    window.setFrameAutosaveName(name);
    in_sight(window, main);
}

/// Keeps every window where one can take it, whatever happens to it or around
/// it: other displays, another space, the way out of a full screen or back from
/// the zoom. Not while somebody has it in the hand.
pub fn stay_in_sight() {
    let look = block2::RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        if let Some(main) = MainThreadMarker::new() {
            for window in NSApplication::sharedApplication(main).windows() {
                // A sheet hangs from another one, and goes with that.
                let own = window.styleMask().contains(NSWindowStyleMask::Titled);
                if own && window.isVisible() && !window.isSheet() {
                    in_sight(&window, main);
                }
            }
        }
    });
    let here = NSNotificationCenter::defaultCenter();
    let spaces = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit's own notifications, told on the main thread. Envelope
    // listens as long as it runs.
    unsafe {
        for (center, what) in [
            (&here, NSApplicationDidChangeScreenParametersNotification),
            (&here, NSApplicationDidBecomeActiveNotification),
            (&here, NSWindowDidMoveNotification),
            (&here, NSWindowDidExitFullScreenNotification),
            // In the space of a full screen there is no menu bar, so a window
            // that comes up meanwhile may be put where it is on all others.
            (&spaces, NSWorkspaceActiveSpaceDidChangeNotification),
        ] {
            let _ =
                center.addObserverForName_object_queue_usingBlock(Some(what), None, None, &look);
        }
    }
}

/// Moves a window whose strip can't be reached: one that lies below the menu
/// bar can be neither shut nor moved.
fn in_sight(window: &NSWindow, main: MainThreadMarker) {
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    let frame = window.frame();
    if NSScreen::screens(main)
        .iter()
        .any(|s| reaches(frame, room(&s)))
    {
        return;
    }
    if let Some(screen) = window.screen().or_else(|| NSScreen::mainScreen(main)) {
        window.setFrame_display(reachable(frame, room(&screen)), true);
    }
}

/// What of a display is free for windows. The menu bar takes some of it, but
/// not while there is a full screen: then there is still the camera.
fn room(screen: &NSScreen) -> NSRect {
    let (all, mut free) = (screen.frame(), screen.visibleFrame());
    let over = free.max().y - (all.max().y - screen.safeAreaInsets().top);
    if over > 0.0 {
        free.size.height -= over;
    }
    free
}

/// So much of its strip is enough to take a window by.
const GRASP: f64 = 160.0;

/// Whether one can take the window that lies here. (`y` goes up.)
fn reaches(window: NSRect, room: NSRect) -> bool {
    let (from, to) = (window.min(), window.max());
    let near = 1.0;
    to.x.min(room.max().x) - from.x.max(room.min().x) >= GRASP
        && to.y <= room.max().y + near
        && to.y - STRIP >= room.min().y - near
}

/// The nearest place where one can, and no larger than there is room.
fn reachable(window: NSRect, room: NSRect) -> NSRect {
    let width = window.size.width.min(room.size.width);
    let height = window.size.height.min(room.size.height);
    let within = |at: f64, from: f64, to: f64| at.min(to).max(from);
    let left = within(window.min().x, room.min().x, room.max().x - width);
    let top = within(window.max().y, room.min().y + height, room.max().y);
    NSRect::new(NSPoint::new(left, top - height), NSSize::new(width, height))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    /// A display of 1728 by 1117 whose menu bar is 37 high.
    fn free() -> NSRect {
        rect(0.0, 0.0, 1728.0, 1080.0)
    }

    #[test]
    fn a_window_below_the_menu_bar_comes_out() {
        // Where full screen had left it: at the corner of the display.
        let lost = rect(0.0, 237.0, 1400.0, 880.0);
        assert!(!reaches(lost, free()));
        let found = reachable(lost, free());
        assert_eq!(found, rect(0.0, 200.0, 1400.0, 880.0));
        assert!(reaches(found, free()));
    }

    #[test]
    fn one_that_can_be_reached_stays_where_it_is() {
        // Partly over an edge, and below the Dock: as one likes.
        assert!(reaches(rect(1400.0, -300.0, 1400.0, 880.0), free()));
        assert!(reaches(rect(-1200.0, 100.0, 1400.0, 880.0), free()));
        assert!(reaches(rect(100.0, 200.0, 1400.0, 880.0), free()));
    }

    #[test]
    fn one_of_a_larger_display_fits_again() {
        let large = rect(-2560.0, 900.0, 2560.0, 1400.0);
        assert!(!reaches(large, free()));
        assert_eq!(reachable(large, free()), free());
    }
}
