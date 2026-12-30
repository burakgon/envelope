//! Whether anybody is at the computer: a version that waits takes over when
//! nobody is.

use std::time::Duration;

use objc2_core_graphics::{
    CGEventSource, CGEventSourceStateID, CGEventType, CGSessionCopyCurrentDictionary,
};
use objc2_foundation::{NSDictionary, NSNumber, ns_string};

/// How often the system is asked.
const AGAIN: Duration = Duration::from_secs(60);

/// Comes back once nobody has touched the computer for this long.
pub async fn for_long(after: Duration) {
    loop {
        tokio::time::sleep(AGAIN.min(after)).await;
        if untouched() >= after {
            return;
        }
    }
}

/// How long ago somebody pressed a key or moved the pointer.
fn untouched() -> Duration {
    const ANYTHING: CGEventType = CGEventType(u32::MAX);
    let seconds = CGEventSource::seconds_since_last_event_type(
        CGEventSourceStateID::CombinedSessionState,
        ANYTHING,
    );
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

/// Whether the person pays for what goes over the connection, as with a
/// phone's, or wants little to go over it (Low Data Mode).
pub async fn is_metered() -> bool {
    super::signals::is_metered()
}

/// Whether the screen is being locked. The lock takes the focus, and a moment
/// later the session says that it is there.
pub async fn is_being_locked() -> bool {
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if is_locked() {
            return true;
        }
    }
    false
}

fn is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    // SAFETY: the two kinds of dictionaries are the same thing.
    let session = unsafe { &*(&raw const *session).cast::<NSDictionary>() };
    session
        .objectForKey(ns_string!("CGSSessionScreenIsLocked"))
        .and_then(|locked| locked.downcast::<NSNumber>().ok())
        .is_some_and(|locked| locked.boolValue())
}
