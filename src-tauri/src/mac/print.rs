//! Paper. A letter is printed from a frame of its own in the page
//! (`src/lib/utils/print.ts`), and WebKit on macOS leaves that to the app: it
//! asks the delegate of the web view, which wry's does not answer.

use std::ffi::c_void;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, NSObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSPrintInfo, NSPrintOperation, NSView};
use objc2_foundation::{NSCopying, NSObjectProtocol, NSSize};
use tauri::WebviewWindow;

/// Around what is printed, in points: 16 mm, as the page itself says to the
/// engines that ask it.
const MARGIN: f64 = 16.0 / 25.4 * 72.0;

/// Has a window print what its page prints.
pub fn from(window: &WebviewWindow) {
    let changed = window.with_webview(|webview| {
        type Prints =
            unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSView, &AnyObject, NSSize, Done);
        // SAFETY: the web view is there, and this runs on the main thread. The
        // method is of the type that WebKit declares for it
        // (WKUIDelegatePrivate.h), and nobody else has given it to this class.
        unsafe {
            let view = &*webview.inner().cast::<AnyObject>();
            let delegate: Option<Retained<AnyObject>> = msg_send![view, UIDelegate];
            let Some(delegate) = delegate else {
                return;
            };
            objc2::ffi::class_addMethod(
                (&raw const *delegate.class()).cast_mut(),
                sel!(_webView:printFrame:pdfFirstPageSize:completionHandler:),
                std::mem::transmute::<Prints, Imp>(print),
                c"v@:@@{CGSize=dd}@?".as_ptr(),
            );
            // WebKit looks at what it answers as it is set.
            let _: () = msg_send![view, setUIDelegate: None::<&AnyObject>];
            let _: () = msg_send![view, setUIDelegate: &*delegate];
        }
    });
    if let Err(e) = changed {
        tracing::warn!("nothing can be printed: {e}");
    }
}

/// What the page waits for: its letter has to be there until it is printed.
type Done<'a> = &'a DynBlock<dyn Fn()>;

unsafe extern "C-unwind" fn print(
    _: &AnyObject,
    _: Sel,
    view: &NSView,
    frame: &AnyObject,
    _: NSSize,
    done: Done,
) {
    let begun = begin(view, frame, done);
    if let Err(e) = begun {
        tracing::warn!("a letter is not printed: {e}");
        done.call(());
    }
}

fn begin(view: &NSView, frame: &AnyObject, done: Done) -> Result<(), &'static str> {
    let main = MainThreadMarker::new().ok_or("not on the main thread")?;
    let window = view.window().ok_or("its window is gone")?;
    let prints = sel!(_printOperationWithPrintInfo:forFrame:);
    if !view.respondsToSelector(prints) {
        return Err("this WebKit does not print single frames");
    }
    let info = NSPrintInfo::sharedPrintInfo().copy();
    info.setTopMargin(MARGIN);
    info.setBottomMargin(MARGIN);
    info.setLeftMargin(MARGIN);
    info.setRightMargin(MARGIN);
    info.setHorizontallyCentered(false);
    info.setVerticallyCentered(false);
    // SAFETY: of the type that WebKit declares for it (WKWebViewPrivate.h).
    let operation: Option<Retained<NSPrintOperation>> =
        unsafe { msg_send![view, _printOperationWithPrintInfo: &*info, forFrame: frame] };
    let operation = operation.ok_or("there is nothing to print")?;
    let printing = Printing::new(main, done.copy());
    // SAFETY: the method is there and of the type that AppKit asks for. The
    // operation does not hold on to whom it tells, so that comes along, and is
    // let go of there.
    unsafe {
        operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            &window,
            Some(&*(&raw const *printing).cast::<AnyObject>()),
            Some(sel!(operation:ended:with:)),
            Retained::into_raw(printing).cast::<c_void>(),
        );
    }
    Ok(())
}

define_class!(
    // SAFETY: NSObject asks nothing of the classes made from it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EnvelopePrinting"]
    #[ivars = RcBlock<dyn Fn()>]
    struct Printing;

    impl Printing {
        #[unsafe(method(operation:ended:with:))]
        fn ended(&self, _: &NSPrintOperation, _: bool, itself: *mut c_void) {
            self.ivars().call(());
            // SAFETY: it was given away for this, once.
            drop(unsafe { Retained::from_raw(itself.cast::<Printing>()) });
        }
    }
);

impl Printing {
    fn new(main: MainThreadMarker, done: RcBlock<dyn Fn()>) -> Retained<Self> {
        let printing = Self::alloc(main).set_ivars(done);
        // SAFETY: NSObject's `init` is of this type.
        unsafe { msg_send![super(printing), init] }
    }
}
