//! Invitation subjects use the interface catalogs even when no web view is open.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::engine::Engine;

pub(super) const ENGLISH: &str = "Invitation";

#[derive(serde::Deserialize)]
struct InvitationText {
    #[serde(rename = "invite.invitation")]
    label: String,
}

static LABELS: LazyLock<HashMap<&str, String>> = LazyLock::new(|| {
    macro_rules! catalogs {
        ($($locale:literal),+ $(,)?) => {
            [$(
                ($locale, include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"), "/../../src/lib/i18n/locales/", $locale, ".json"
                ))),
            )+]
        };
    }

    catalogs!(
        "de", "en", "es", "fr", "it", "ja", "pl", "pt-BR", "tr", "zh-CN"
    )
    .into_iter()
    .filter_map(|(locale, json)| {
        let text = serde_json::from_str::<InvitationText>(json).ok()?;
        (!text.label.trim().is_empty()).then_some((locale, text.label))
    })
    .collect()
});

pub(super) fn subject_prefix(engine: &Engine) -> &'static str {
    let setting = engine.get_setting("language").ok().flatten();
    match setting.as_ref().and_then(serde_json::Value::as_str) {
        None | Some("system") => label_for_locales(sys_locale::get_locales()),
        Some(locale) => label_for_locales([locale]),
    }
}

fn label_for_locales(locales: impl IntoIterator<Item = impl AsRef<str>>) -> &'static str {
    locales
        .into_iter()
        .find_map(|locale| {
            let normalized = locale.as_ref().to_ascii_lowercase();
            let mut parts = normalized.split('-');
            let catalog = match parts.next()? {
                "pt" => "pt-BR",
                // Like the interface, use only the Simplified Chinese catalog.
                "zh" => match parts.next() {
                    Some("hant" | "tw" | "hk" | "mo") => return None,
                    _ => "zh-CN",
                },
                language => language,
            };
            LABELS.get(catalog).map(String::as_str)
        })
        .or_else(|| LABELS.get("en").map(String::as_str))
        .unwrap_or(ENGLISH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_label_uses_the_first_supported_locale() {
        assert_eq!(label_for_locales(["de-AT", "en"]), "Einladung");
        assert_eq!(label_for_locales(["nl-NL", "pt-PT"]), "Convite");
        assert_eq!(label_for_locales(["zh-Hant", "it"]), "Invito");
        assert_eq!(label_for_locales(["zh-Hans-TW", "en"]), "日程邀请");
    }

    #[test]
    fn invitation_label_falls_back_to_english() {
        assert_eq!(label_for_locales(["nl-NL"]), "Invitation");
        assert_eq!(label_for_locales(std::iter::empty::<&str>()), "Invitation");
    }
}
