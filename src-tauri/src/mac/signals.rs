//! macOS says when the connection needs a look: the computer woke up, or has
//! another network.

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};

use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};
use tauri::AppHandle;

use crate::signals;

/// The way out costs money, or little is to go over it.
static METERED: AtomicBool = AtomicBool::new(false);

pub fn is_metered() -> bool {
    METERED.load(Ordering::Relaxed)
}

/// Begins to listen.
pub fn watch(app: &AppHandle) {
    let handle = app.clone();
    let woke = RcBlock::new(move |_| signals::woke(&handle));
    // SAFETY: the name is a notification's, and what is called can be sent
    // to other threads.
    let watches = unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidWakeNotification),
                None,
                None,
                &woke,
            )
    };
    // As long as Envelope runs.
    std::mem::forget(watches);
    network(app.clone());
}

/// Envelope is told of new mail over a connection that it keeps open. macOS
/// would let an app with nothing on screen fall asleep over it.
pub fn stay_awake() {
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        ns_string!("Waits for new mail and reminders"),
    );
    std::mem::forget(activity);
}

// `nw_path_monitor` of Network.framework. It is an API of C, and these few
// functions are all that is needed of it.
type Monitor = *mut c_void;
type Path = *mut c_void;
const SATISFIED: c_int = 1;
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> Monitor;
    fn nw_path_monitor_set_queue(monitor: Monitor, queue: &DispatchQueue);
    fn nw_path_monitor_set_update_handler(monitor: Monitor, handler: &DynBlock<dyn Fn(Path)>);
    fn nw_path_monitor_start(monitor: Monitor);
    fn nw_path_get_status(path: Path) -> c_int;
    fn nw_path_is_expensive(path: Path) -> bool;
    fn nw_path_is_constrained(path: Path) -> bool;
}

fn network(app: AppHandle) {
    let told = AtomicBool::new(false);
    let changes = RcBlock::new(move |path: Path| {
        // SAFETY: the path is there while this runs.
        let (available, metered) = unsafe {
            (
                nw_path_get_status(path) == SATISFIED,
                nw_path_is_expensive(path) || nw_path_is_constrained(path),
            )
        };
        METERED.store(metered, Ordering::Relaxed);
        // The first time it says how things are, not that they changed.
        if told.swap(true, Ordering::Relaxed) {
            signals::network_changed(&app, available);
        }
    });
    let queue = DispatchQueue::new("io.github.burakgon.Envelope.network", None);
    // SAFETY: in the order the header asks for. The monitor stays as long as
    // Envelope runs, and keeps the queue and what it calls.
    unsafe {
        let monitor = nw_path_monitor_create();
        if monitor.is_null() {
            return;
        }
        nw_path_monitor_set_queue(monitor, &queue);
        nw_path_monitor_set_update_handler(monitor, &changes);
        nw_path_monitor_start(monitor);
    }
}
