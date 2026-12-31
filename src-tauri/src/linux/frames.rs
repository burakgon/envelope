//! How smoothly the windows move: as many pictures a second as the screen
//! shows, and none of them held up on its way.
//!
//! GTK 3 and the WebKit in the AppImage have four things against that:
//!
//! - Our windows are transparent, for their round corners. GTK lays WebKit's
//!   picture over what it has painted itself then, and copies that to the card
//!   for every single one, although it is empty: 59 MB on a 4K screen, which
//!   takes 10 ms of the 16 there are. It doesn't when the picture has no
//!   transparency, so that is what it hears ([`lays_over`]). The picture brings
//!   its transparent corners along all the same.
//! - WebKit keeps to about 60 pictures a second, whatever the screen can do.
//!   That is a setting ([`no_limit`]).
//! - Where it can't wait for the screen, it goes by a timer of 60 a second:
//!   with NVIDIA's driver, and wherever the driver and the desktop tell another
//!   size of the screen. That timer sleeps in [`nanosleep`], which here lasts
//!   as long as the screen shows a picture.
//! - GTK waits a sixtieth of a second from one picture to the next as well. It
//!   asks the desktop for the time of the next one, but not when it paints
//!   through GL, and then nobody writes down how fast the screen is
//!   ([`note`]).

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::atomic::{AtomicI64, AtomicPtr, AtomicUsize, Ordering};

use gtk::prelude::*;
use libc::timespec;
use libloading::os::unix::Library;

/// How long the screen shows a picture, in nanoseconds. 0 as long as nobody
/// knows.
static SHOWS: AtomicI64 = AtomicI64::new(0);

/// A window was made, and not shown yet.
pub fn window_made(window: &tauri::WebviewWindow) {
    use webkit2gtk::WebViewExt;
    let _ = window.with_webview(|view| {
        if let Some(settings) = WebViewExt::settings(&view.inner()) {
            no_limit(&settings);
        }
    });
    let Ok(window) = window.gtk_window() else {
        return;
    };
    if !lays_over() {
        tracing::debug!("GTK paints as it always does");
    }
    // Whichever screen it is on by now.
    window.connect_draw(|window, _| {
        if let Some(window) = window.window()
            && let Some(monitor) = window.display().monitor_at_window(&window)
            && monitor.refresh_rate() > 0
        {
            let shows = 1_000_000_000_000 / i64::from(monitor.refresh_rate());
            SHOWS.store(shows, Ordering::Relaxed);
            if shows < SIXTIETH
                && let Some(picture) = window.frame_clock().and_then(|c| c.current_timings())
            {
                // Half of it, so that no picture has to wait which comes a
                // little early.
                note(&picture, shows / 2000);
            }
        }
        gtk::glib::Propagation::Proceed
    });
}

/// Writes into GTK's notes about a picture for how many microseconds the screen
/// shows it, where nobody has. Before the next one it waits for that long.
fn note(picture: &gtk::gdk::FrameTimings, micros: i64) {
    use gtk::gdk::ffi::gdk_frame_timings_get_refresh_interval as noted;
    use gtk::glib::translate::ToGlibPtr;
    /// Which of the numbers in there it is. 0: not looked for yet.
    static WHICH: AtomicUsize = AtomicUsize::new(0);
    /// There are eight since GTK 3.8, and the first is no whole one.
    const NUMBERS: usize = 8;
    let picture: *mut gtk::gdk::ffi::GdkFrameTimings = picture.to_glib_none().0;
    // SAFETY: the notes are GTK's, which gives them to the thread that paints.
    // They can only be read by its functions. So one number is written after
    // the other until the right one says so, and the others are as before.
    unsafe {
        if noted(picture) != 0 {
            return;
        }
        let numbers = picture.cast::<i64>();
        let which = match WHICH.load(Ordering::Relaxed) {
            0 => (1..NUMBERS).find(|i| {
                let number = numbers.add(*i);
                let before = number.read();
                number.write(before ^ 1);
                let is = noted(picture) != 0;
                number.write(before);
                is
            }),
            NUMBERS => None,
            which => Some(which),
        };
        WHICH.store(which.unwrap_or(NUMBERS), Ordering::Relaxed);
        if let Some(which) = which {
            numbers.add(which).write(micros);
        }
    }
}

/// Has WebKit draw as often as the screen shows a picture. The setting is
/// there since WebKitGTK 2.42.
fn no_limit(settings: &webkit2gtk::Settings) {
    use gtk::glib::translate::ToGlibPtr;
    const NAME: &CStr = c"PreferPageRenderingUpdatesNear60FPS";
    let this = Library::this();
    // SAFETY: these are WebKit's functions as its headers have them. The list
    // is given back, and what is in it is used no longer than it is there.
    let found = unsafe {
        (|| {
            let all = this.get::<unsafe extern "C" fn() -> *mut c_void>(
                b"webkit_settings_get_all_features\0",
            )?;
            let length = this.get::<unsafe extern "C" fn(*mut c_void) -> usize>(
                b"webkit_feature_list_get_length\0",
            )?;
            let get = this.get::<unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void>(
                b"webkit_feature_list_get\0",
            )?;
            let name = this.get::<unsafe extern "C" fn(*mut c_void) -> *const c_char>(
                b"webkit_feature_get_identifier\0",
            )?;
            let set = this.get::<unsafe extern "C" fn(*mut c_void, *mut c_void, c_int)>(
                b"webkit_settings_set_feature_enabled\0",
            )?;
            let unref =
                this.get::<unsafe extern "C" fn(*mut c_void)>(b"webkit_feature_list_unref\0")?;
            let settings: *mut webkit2gtk::ffi::WebKitSettings = settings.to_glib_none().0;
            let list = all();
            let it = (0..length(list))
                .map(|i| get(list, i))
                .find(|f| CStr::from_ptr(name(*f)) == NAME);
            if let Some(it) = it {
                set(settings.cast(), it, 0);
            }
            unref(list);
            Ok::<_, libloading::Error>(it.is_some())
        })()
    };
    if !matches!(found, Ok(true)) {
        tracing::debug!("this WebKit has no limit of 60 pictures a second to lift");
    }
}

type AsksTexture = unsafe extern "C" fn(c_uint, c_int, c_uint, *mut c_int);

/// Where libepoxy keeps what GTK calls for `glGetTexLevelParameteriv`.
static PLACE: AtomicPtr<AtomicPtr<c_void>> = AtomicPtr::new(std::ptr::null_mut());
/// What was there.
static BEFORE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// GTK asks [`texture`] from now on. False where it can't be reached.
fn lays_over() -> bool {
    if !PLACE.load(Ordering::Acquire).is_null() {
        return true;
    }
    // SAFETY: the symbol is a variable with a pointer to a function in it, as
    // everything is that libepoxy has.
    let place = unsafe {
        Library::this().get::<*mut AtomicPtr<c_void>>(b"epoxy_glGetTexLevelParameteriv\0")
    };
    let Ok(place) = place else { return false };
    let place: *mut AtomicPtr<c_void> = *place;
    // SAFETY: it stays where it is for as long as GTK is loaded, which is
    // always. A pointer is read and written there as a whole.
    let before = unsafe { (*place).load(Ordering::Acquire) };
    if before.is_null() {
        return false;
    }
    BEFORE.store(before, Ordering::Release);
    PLACE.store(place, Ordering::Release);
    unsafe { (*place).store(texture as *mut c_void, Ordering::Release) };
    true
}

/// `glGetTexLevelParameteriv` for GTK: a texture has no transparency.
unsafe extern "C" fn texture(target: c_uint, level: c_int, what: c_uint, answer: *mut c_int) {
    const ALPHA_SIZE: c_uint = 0x805F;
    if what == ALPHA_SIZE && through_gl() {
        // SAFETY: GTK gives the place for one number.
        unsafe { *answer = 0 };
        return;
    }
    // The first call finds the driver's function, and puts that into the place.
    // SAFETY: both were set before this could be called, and GTK does so from
    // one thread only.
    unsafe {
        let place = &*PLACE.load(Ordering::Acquire);
        let before = BEFORE.load(Ordering::Acquire);
        place.store(before, Ordering::Release);
        std::mem::transmute::<*mut c_void, AsksTexture>(before)(target, level, what, answer);
        BEFORE.store(place.load(Ordering::Acquire), Ordering::Release);
        place.store(texture as *mut c_void, Ordering::Release);
    }
}

/// Whether GTK paints the window through GL that it asks for. With its first
/// picture it may not yet, and that one would have black corners.
fn through_gl() -> bool {
    const SEEN: &str = "envelope-has-painted";
    let Some(window) = gtk::gdk::GLContext::current().and_then(|c| c.window()) else {
        return false;
    };
    // SAFETY: nobody else has something by this name there, and it is only
    // looked for.
    unsafe {
        let seen = window.data::<()>(SEEN).is_some();
        if !seen {
            window.set_data(SEEN, ());
        }
        seen
    }
}

/// What WebKit's timer asks for: a sixtieth of a second, in whole milliseconds.
const SIXTIETH: i64 = 16_000_000;
/// Its thread.
const TIMER: &[u8] = b"VBlankMonitor\0";

/// `nanosleep` for all that is loaded into Envelope: build.rs sees to that. It
/// is libc's own, but for WebKit's timer on a screen that is faster than that.
///
/// # Safety
///
/// As libc's: `asked` is a time, `left` is a place for one, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nanosleep(asked: *const timespec, left: *mut timespec) -> c_int {
    let shows = SHOWS.load(Ordering::Relaxed);
    // SAFETY: see above.
    let is_timer = (1..SIXTIETH).contains(&shows)
        && !asked.is_null()
        && unsafe { (*asked).tv_sec == 0 && (*asked).tv_nsec == SIXTIETH }
        && is_timer();
    let failed = if is_timer {
        let mut now = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a clock that is always there, and a place for its time.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut now) };
        let next = next(now.tv_sec * 1_000_000_000 + now.tv_nsec, shows);
        let until = timespec {
            tv_sec: next / 1_000_000_000,
            tv_nsec: next % 1_000_000_000,
        };
        // SAFETY: as above.
        unsafe {
            libc::clock_nanosleep(
                libc::CLOCK_MONOTONIC,
                libc::TIMER_ABSTIME,
                &raw const until,
                std::ptr::null_mut(),
            )
        }
    } else {
        // SAFETY: handed on as it came. This is what libc's does.
        unsafe { libc::clock_nanosleep(libc::CLOCK_REALTIME, 0, asked, left) }
    };
    if failed == 0 {
        return 0;
    }
    // SAFETY: this thread's own.
    unsafe { *libc::__errno_location() = failed };
    -1
}

/// The next beat after `now`. They come at even distances, however long it
/// took to do something with the last one.
fn next(now: i64, shows: i64) -> i64 {
    (now / shows + 1) * shows
}

fn is_timer() -> bool {
    let mut name = [0u8; 16];
    // SAFETY: there is room for the longest name a thread can have.
    unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
    name.starts_with(TIMER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sleeps(asked: i64) -> (c_int, Duration) {
        let asked = timespec {
            tv_sec: 0,
            tv_nsec: asked,
        };
        let since = Instant::now();
        // SAFETY: a time, and nothing to write into.
        let said = unsafe { nanosleep(&raw const asked, std::ptr::null_mut()) };
        (said, since.elapsed())
    }

    #[test]
    fn beats_come_at_even_distances() {
        assert_eq!(next(0, 4), 4);
        assert_eq!(next(3, 4), 4);
        assert_eq!(next(4, 4), 8);
        assert_eq!(
            next(1_000_000_001, 4_166_389),
            1_004_099_749 / 4_166_389 * 4_166_389
        );
    }

    #[test]
    fn only_webkits_timer_sleeps_for_as_long_as_the_screen_shows_a_picture() {
        SHOWS.store(4_000_000, Ordering::Relaxed);
        let (said, took) = sleeps(SIXTIETH);
        assert_eq!(said, 0);
        assert!(took >= Duration::from_millis(16), "{took:?}");
        let timer = std::thread::Builder::new().name("VBlankMonitor".into());
        let timer = timer.spawn(|| {
            let beats: Vec<_> = (0..20).map(|_| sleeps(SIXTIETH)).collect();
            (beats, sleeps(20_000_000).1)
        });
        let (beats, other) = timer.unwrap().join().unwrap();
        assert!(beats.iter().all(|(said, _)| *said == 0));
        let all: Duration = beats.iter().map(|(_, took)| *took).sum();
        assert!(all >= Duration::from_millis(76), "{all:?}");
        // One may come late where there is a lot to do, but not all of them.
        let shortest = beats.iter().map(|(_, took)| *took).min().unwrap();
        assert!(shortest < Duration::from_millis(12), "{shortest:?}");
        assert!(other >= Duration::from_millis(20), "{other:?}");
    }

    #[test]
    fn it_fails_as_libc_does() {
        assert_eq!(sleeps(2_000_000_000).0, -1);
        let why = std::io::Error::last_os_error().raw_os_error();
        assert_eq!(why, Some(libc::EINVAL));
    }
}
