//! Envelope's icon by day and by night. The desktop says whether it is a light
//! one, and when that changes: what is in the menu, the dock and the task bar
//! has the icon that goes with it. The one in the panel is a name in a folder,
//! so that the desktop draws it in the colour of the others next to it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use futures::StreamExt;
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Wry};

/// What the desktop prefers, as it says it; 0 is neither.
const DARK: u32 = 1;
const LIGHT: u32 = 2;
/// Dark is what Envelope is where nobody says anything.
static PREFERS: AtomicU32 = AtomicU32::new(DARK);

/// Whether it is the icon for the day. As with windows, that is what a desktop
/// has that does not prefer dark: GNOME says no more than that of a light one.
pub fn by_day() -> bool {
    PREFERS.load(Ordering::Relaxed) != DARK
}

/// Whether the panel is a light one. There are many where all else is light and
/// the panel is not: it is one only where the desktop says light.
fn on_light() -> bool {
    PREFERS.load(Ordering::Relaxed) == LIGHT
}

/// Has the icon go with the desktop from now on.
pub fn follow(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let bus = zbus::Connection::session().await;
        let says = match &bus {
            Ok(bus) => asked(bus).await,
            Err(_) => None,
        };
        put_on(&app, says.unwrap_or(DARK)).await;
        if let Ok(bus) = bus
            && let Err(e) = told(&bus, &app).await
        {
            tracing::debug!("the desktop does not say when it turns light or dark: {e}");
        }
    });
}

/// The icon goes with this from now on.
async fn put_on(app: &AppHandle, prefers: u32) {
    PREFERS.store(prefers, Ordering::Relaxed);
    if let Some(tray) = crate::tray::icon(app) {
        in_panel(&tray);
    }
    let _ = tauri::async_runtime::spawn_blocking(super::appimage::join_menu).await;
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const AT: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const WHICH: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");

fn read(value: &zbus::Variant<'_>) -> Option<u32> {
    match value {
        // An answer comes in one more than news does.
        zbus::Variant::Variant(inner) => read(inner),
        value => u32::try_from(value).ok(),
    }
}

async fn asked(bus: &zbus::Connection) -> Option<u32> {
    let answer = bus
        .call_method(Some(PORTAL), AT, Some(SETTINGS), "Read", &WHICH)
        .await
        .ok()?;
    read(&answer.body().deserialize().ok()?)
}

/// Goes on for as long as the desktop does.
async fn told(bus: &zbus::Connection, app: &AppHandle) -> zbus::Result<()> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(PORTAL)
        .interface(SETTINGS)
        .member("SettingChanged")
        .arg(0, WHICH.0)
        .arg(1, WHICH.1)
        .build()?;
    let mut changes = zbus::MessageStream::for_match_rule(rule, bus, None).await?;
    while let Some(change) = changes.next().await {
        let change = change?;
        let body = change.body();
        let (_, _, value) = body.deserialize::<(&str, &str, zbus::Variant<'_>)>()?;
        if let Some(prefers) = read(&value)
            && prefers != PREFERS.load(Ordering::Relaxed)
        {
            put_on(app, prefers).await;
        }
    }
    Ok(())
}

/// The mark at each size, on whole pixels there, and the folder it lies in.
const SIZES: [(&str, &str); 6] = [
    (
        "16x16",
        include_str!("../../../packaging/icons/panel/16.svg"),
    ),
    (
        "22x22",
        include_str!("../../../packaging/icons/panel/22.svg"),
    ),
    (
        "24x24",
        include_str!("../../../packaging/icons/panel/24.svg"),
    ),
    (
        "32x32",
        include_str!("../../../packaging/icons/panel/32.svg"),
    ),
    (
        "48x48",
        include_str!("../../../packaging/icons/panel/48.svg"),
    ),
    (
        "scalable",
        include_str!("../../../packaging/icons/panel/22.svg"),
    ),
];
/// Its colour in the drawings, and the one for panels that are light. KDE and
/// GNOME put their own in the place of both.
const ON_DARK: &str = "#f2f2f2";
const ON_LIGHT: &str = "#2a2a2a";

/// GNOME takes the end of it for a sign that it may choose the colour. There is
/// no other hyphen: where KDE does not know a name, it tries what is before one.
fn name(light: bool) -> &'static str {
    if light {
        "EnvelopeMoonOnLight-symbolic"
    } else {
        "EnvelopeMoon-symbolic"
    }
}

/// Puts the drawings where the desktop finds them.
fn lay_out(base: &Path) -> std::io::Result<PathBuf> {
    // KDE only looks in folders that are called so.
    let folder = base.join("envelope/icons");
    for light in [false, true] {
        for (size, drawing) in SIZES {
            let dir = folder.join("hicolor").join(size).join("status");
            std::fs::create_dir_all(&dir)?;
            let colour = if light { ON_LIGHT } else { ON_DARK };
            std::fs::write(
                dir.join(format!("{}.svg", name(light))),
                drawing.replace(ON_DARK, colour),
            )?;
        }
    }
    Ok(folder)
}

/// Gives the icon in the panel its name. Where that does not work, it keeps the
/// picture it has.
pub fn in_panel(tray: &TrayIcon<Wry>) {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = match base.or_else(dirs::cache_dir).map(|base| lay_out(&base)) {
        Some(Ok(folder)) => folder,
        Some(Err(e)) => return tracing::warn!("no drawings for the panel: {e}"),
        None => return,
    };
    let named = tray.with_inner_tray_icon(move |tray| {
        // SAFETY: this is on the main thread, as everything of GTK's, and the
        // tray has its indicator for as long as it is there. All there is in
        // one is the pointer to GTK's object, which nobody gives back when a
        // copy goes.
        let mut indicator = unsafe { std::ptr::read(tray.app_indicator()) };
        indicator.set_icon_theme_path(&folder.to_string_lossy());
        indicator.set_icon_full(name(on_light()), "Envelope");
    });
    if let Err(e) = named {
        tracing::warn!("the icon in the panel stays as it is: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_says_what_it_prefers() {
        let answer = |value: zbus::Variant<'static>| zbus::Variant::Variant(Box::new(value));
        assert_eq!(read(&LIGHT.into()), Some(LIGHT));
        assert_eq!(read(&answer(DARK.into())), Some(DARK));
        assert_eq!(read(&"light".into()), None);
    }

    #[test]
    fn neither_is_the_day_on_a_dark_panel() {
        let icons = |prefers| {
            PREFERS.store(prefers, Ordering::Relaxed);
            (by_day(), on_light())
        };
        assert_eq!(icons(LIGHT), (true, true));
        assert_eq!(icons(0), (true, false));
        assert_eq!(icons(DARK), (false, false));
    }

    #[test]
    fn the_panel_has_a_drawing_for_each_size_and_ground() {
        let base = std::env::temp_dir().join(format!("envelope-panel-{}", std::process::id()));
        let folder = lay_out(&base).unwrap();
        assert!(folder.ends_with("envelope/icons"));
        for (light, colour) in [(false, ON_DARK), (true, ON_LIGHT)] {
            let at = |size: &str| {
                let file = format!("hicolor/{size}/status/{}.svg", name(light));
                std::fs::read_to_string(folder.join(file)).unwrap()
            };
            for (size, _) in SIZES {
                let drawing = at(size);
                assert!(drawing.contains(colour), "{size}");
                // What KDE looks for, to put its own colour there.
                assert!(drawing.contains("current-color-scheme"), "{size}");
            }
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
