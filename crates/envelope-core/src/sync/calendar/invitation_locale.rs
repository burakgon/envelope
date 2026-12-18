//! Invitation subjects use the interface catalogs even when no web view is open.

use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::format::{Fixed, Item, StrftimeItems};
use chrono::{DateTime, Locale};
use chrono_tz::Tz;

use super::ItipMail;
use crate::engine::Engine;

#[derive(serde::Deserialize)]
struct CalendarMailText {
    #[serde(rename = "invite.invitation")]
    invitation: Option<String>,
    #[serde(rename = "invite.cancelled")]
    cancelled: Option<String>,
}

static LABELS: LazyLock<HashMap<&str, (CalendarMailText, Locale)>> = LazyLock::new(|| {
    macro_rules! catalogs {
        ($($tag:literal => $locale:ident),+ $(,)?) => {
            [$(
                ($tag, Locale::$locale, include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"), "/../../src/lib/i18n/locales/", $tag, ".json"
                ))),
            )+]
        };
    }

    catalogs!(
        "de" => de_DE,
        "en" => en_US,
        "es" => es_ES,
        "fr" => fr_FR,
        "it" => it_IT,
        "ja" => ja_JP,
        "pl" => pl_PL,
        "pt-BR" => pt_BR,
        "tr" => tr_TR,
        "zh-CN" => zh_CN,
    )
    .into_iter()
    .filter_map(|(tag, locale, json)| {
        let text = serde_json::from_str::<CalendarMailText>(json).ok()?;
        Some((tag, (text, locale)))
    })
    .collect()
});

pub(super) fn subject_text(engine: &Engine, mail: ItipMail) -> (&'static str, Locale) {
    let setting = engine.get_setting("language").ok().flatten();
    match setting.as_ref().and_then(serde_json::Value::as_str) {
        None | Some("system") => text_for_locales(sys_locale::get_locales(), mail),
        Some(locale) => text_for_locales([locale], mail),
    }
}

fn text_for_locales(
    locales: impl IntoIterator<Item = impl AsRef<str>>,
    mail: ItipMail,
) -> (&'static str, Locale) {
    let label = |(text, locale): &'static (CalendarMailText, Locale)| {
        match mail {
            ItipMail::Invitation | ItipMail::Update => text.invitation.as_deref(),
            ItipMail::Cancellation => text.cancelled.as_deref(),
        }
        .filter(|label| !label.trim().is_empty())
        .map(|label| (label, *locale))
    };
    let english = match mail {
        ItipMail::Invitation | ItipMail::Update => "Invitation",
        ItipMail::Cancellation => "Event cancelled",
    };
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
            LABELS.get(catalog).and_then(label)
        })
        .or_else(|| LABELS.get("en").and_then(label))
        .unwrap_or((english, Locale::en_US))
}

fn capitalize_initial(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut capitalized: String = first.to_uppercase().collect();
    capitalized.push_str(chars.as_str());
    capitalized
}

pub(super) fn format_date(date: &DateTime<Tz>, locale: Locale) -> String {
    let pattern = match locale {
        Locale::de_DE => "%A, %-d. %B %Y %H:%M",
        Locale::es_ES | Locale::pt_BR => "%A, %-d de %B de %Y %H:%M",
        Locale::fr_FR | Locale::it_IT | Locale::pl_PL => "%A %-d %B %Y %H:%M",
        Locale::ja_JP | Locale::zh_CN => "%Y年%-m月%-d日 %A %H:%M",
        Locale::tr_TR => "%-d %B %Y %A %H:%M",
        _ => "%A, %B %-d, %Y %H:%M",
    };
    // Capitalize only the names; literals such as "de" stay as written.
    let weekday = capitalize_initial(&date.format_localized("%A", locale).to_string());
    let month = capitalize_initial(&date.format_localized("%B", locale).to_string());
    let items = StrftimeItems::new(pattern).map(|item| match item {
        Item::Fixed(Fixed::LongWeekdayName) => Item::Literal(&weekday),
        Item::Fixed(Fixed::LongMonthName) => Item::Literal(&month),
        item => item,
    });
    date.format_localized_with_items(items, locale).to_string()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn invitation_label_uses_the_first_supported_locale() {
        assert_eq!(
            text_for_locales(["de-AT", "en"], ItipMail::Invitation),
            ("Einladung", Locale::de_DE)
        );
        assert_eq!(
            text_for_locales(["nl-NL", "pt-PT"], ItipMail::Invitation),
            ("Convite", Locale::pt_BR)
        );
        assert_eq!(
            text_for_locales(["zh-Hant", "it"], ItipMail::Invitation),
            ("Invito", Locale::it_IT)
        );
        assert_eq!(
            text_for_locales(["zh-Hans-TW", "en"], ItipMail::Invitation),
            ("日程邀请", Locale::zh_CN)
        );
    }

    #[test]
    fn invitation_label_falls_back_to_english() {
        assert_eq!(
            text_for_locales(["nl-NL"], ItipMail::Invitation),
            ("Invitation", Locale::en_US)
        );
        assert_eq!(
            text_for_locales(std::iter::empty::<&str>(), ItipMail::Invitation),
            ("Invitation", Locale::en_US)
        );
    }

    #[test]
    fn cancellation_uses_the_existing_label_and_locale() {
        assert_eq!(
            text_for_locales(["de-AT"], ItipMail::Cancellation),
            ("Termin abgesagt", Locale::de_DE)
        );
        assert_eq!(
            text_for_locales(["nl-NL"], ItipMail::Cancellation),
            ("Event cancelled", Locale::en_US)
        );
    }

    #[test]
    fn invitation_date_capitalizes_names_and_keeps_connectors_lowercase() {
        let date = Tz::UTC.with_ymd_and_hms(2030, 3, 4, 10, 0, 0).unwrap();
        assert_eq!(
            format_date(&date, Locale::es_ES),
            "Lunes, 4 de Marzo de 2030 10:00"
        );
        assert_eq!(
            format_date(&date, Locale::pt_BR),
            "Segunda, 4 de Março de 2030 10:00"
        );
        assert_eq!(
            format_date(&date, Locale::en_US),
            "Monday, March 4, 2030 10:00"
        );
        let wednesday = Tz::UTC.with_ymd_and_hms(2030, 3, 6, 10, 0, 0).unwrap();
        assert_eq!(
            format_date(&wednesday, Locale::pl_PL),
            "Środa 6 Marca 2030 10:00"
        );
    }
}
