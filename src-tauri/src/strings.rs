//! Texts shown outside the web view (notifications, the tray menu) in the
//! interface language. The interface sends its translations once it has
//! loaded, and they are kept for the next start, when Envelope may run in the
//! tray with no interface loaded; for anything missing, English is used.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

/// The translations as kept between starts, with the version that kept them:
/// a newer one may have texts the older did not.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    version: String,
    strings: HashMap<String, String>,
}

/// The translations are this version's, and kept.
static CURRENT: AtomicBool = AtomicBool::new(false);

fn table() -> &'static RwLock<HashMap<String, String>> {
    static TABLE: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Replaces the translations.
pub fn set(strings: HashMap<String, String>) {
    if let Ok(mut t) = table().write() {
        *t = strings;
    }
}

/// Whether the translations are this version's: given by the interface, or
/// kept by this version before. Kept by an older one, they are used until the
/// interface gives them again.
pub fn known() -> bool {
    CURRENT.load(Ordering::Relaxed)
}

/// Where the translations are kept between starts. A phone reads them there
/// too, while Envelope does not run (envelope-phone), and empties the other
/// place when it likes.
fn file() -> PathBuf {
    let paths = crate::here::Paths::standard();
    let place = if cfg!(mobile) {
        paths.data
    } else {
        paths.cache
    };
    place.join("native-strings.json")
}

/// Takes the translations kept from before, if any.
pub fn load() {
    let kept = std::fs::read(file())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok());
    if let Some(kept) = kept {
        CURRENT.store(kept.version == env!("CARGO_PKG_VERSION"), Ordering::Relaxed);
        set(kept.strings);
    }
}

/// Replaces the translations with the interface's, and keeps them when they
/// are not kept yet.
pub fn remember(strings: HashMap<String, String>) {
    if known() && table().read().is_ok_and(|t| *t == strings) {
        return;
    }
    let kept = Kept {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        strings,
    };
    let json = serde_json::to_vec(&kept);
    set(kept.strings);
    let path = file();
    let saved = json.map_err(std::io::Error::other).and_then(|json| {
        // At the first start no engine has made it.
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let partial = path.with_extension("json.partial");
        std::fs::write(&partial, json)?;
        std::fs::rename(&partial, &path)
    });
    match saved {
        Ok(()) => CURRENT.store(true, Ordering::Relaxed),
        Err(e) => {
            tracing::warn!("could not keep the texts of notifications and the tray menu: {e}")
        }
    }
}

/// Those of notifications.
#[cfg(target_os = "ios")]
pub fn of_notifications() -> HashMap<String, String> {
    let all = table().read().map(|t| t.clone()).unwrap_or_default();
    let sorts = ["native.notify.", "native.reminder.", "native.task."];
    all.into_iter()
        .filter(|(key, _)| sorts.iter().any(|sort| key.starts_with(sort)))
        .collect()
}

/// The text for `key`, or `english` when there is no translation.
pub fn get(key: &str, english: &str) -> String {
    table()
        .read()
        .ok()
        .and_then(|t| t.get(key).filter(|s| !s.is_empty()).cloned())
        .unwrap_or_else(|| english.to_owned())
}

/// [`get`] with `{name}` placeholders filled in.
pub fn fill(key: &str, english: &str, args: &[(&str, &str)]) -> String {
    let mut text = get(key, english);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_english_and_fills_placeholders() {
        assert_eq!(get("native.test.missing", "Archive"), "Archive");
        set(HashMap::from([
            (
                "native.test.count".to_string(),
                "{count} neue Nachrichten".to_string(),
            ),
            ("native.test.empty".to_string(), String::new()),
        ]));
        assert_eq!(
            fill(
                "native.test.count",
                "{count} new messages",
                &[("count", "3")]
            ),
            "3 neue Nachrichten"
        );
        assert_eq!(get("native.test.empty", "Open"), "Open");
        set(HashMap::new());
    }
}
