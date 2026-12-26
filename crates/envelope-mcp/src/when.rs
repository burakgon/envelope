//! Times as agents give and get them: RFC 3339 in the person's time zone.

use chrono::{DateTime, Datelike, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone};
use chrono_tz::Tz;

use crate::fail::{Fail, Result, told};

/// A day, or a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Day(NaiveDate),
    At(i64),
}

pub fn local(ms: i64, tz: Tz) -> DateTime<Tz> {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&tz)
}

/// `2026-12-28T09:00:00+03:00`
pub fn rfc3339(ms: i64, tz: Tz) -> String {
    local(ms, tz).to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// The first moment of a day: midnight, or the first after it where the clock
/// skips midnight.
pub fn day_start(day: NaiveDate, tz: Tz) -> i64 {
    let mut at = day.and_hms_opt(0, 0, 0).unwrap_or_default();
    for _ in 0..8 {
        match tz.from_local_datetime(&at) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => return t.timestamp_millis(),
            LocalResult::None => at += chrono::TimeDelta::minutes(30),
        }
    }
    day.and_hms_opt(0, 0, 0)
        .unwrap_or_default()
        .and_utc()
        .timestamp_millis()
}

pub fn next_day(day: NaiveDate) -> NaiveDate {
    day.succ_opt().unwrap_or(day)
}

/// A time zone by its IANA name (or the name Windows has for it).
pub fn zone(name: &str) -> Result<Tz> {
    envelope_core::envelope_ical::resolve_tzid(name.trim()).ok_or_else(|| {
        Fail::Told(format!(
            "{} is not a time zone. Use a name such as Europe/Istanbul.",
            crate::text::quoted(name, 60)
        ))
    })
}

/// Reads `2026-12-28`, `2026-12-28T09:00` (on the clock of `tz`) or
/// `2026-12-28T09:00:00+03:00`. When the agent named the zone as well, an
/// offset that is not the zone's on that day is a mistake (summer time,
/// mostly) that must not move a meeting by an hour.
pub fn parse(text: &str, tz: Tz, named: bool) -> Result<When> {
    let t = text.trim();
    if let Ok(day) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return sane(day.year(), text).map(|()| When::Day(day));
    }
    let with_offset = DateTime::parse_from_rfc3339(t)
        .or_else(|_| DateTime::parse_from_str(t, "%Y-%m-%dT%H:%M%:z"))
        .or_else(|_| DateTime::parse_from_str(&t.replace('Z', "+00:00"), "%Y-%m-%dT%H:%M%:z"));
    if let Ok(at) = with_offset {
        sane(at.year(), text)?;
        let here = at.with_timezone(&tz);
        let (given, is) = (at.offset().fix(), here.offset().fix());
        if named && given != is && !(given.local_minus_utc() == 0 && t.ends_with('Z')) {
            return told(format!(
                "At that time {tz} is at {is}, not {given}. Give the local time without an offset, \
                 as in {}, or with the right one.",
                at.naive_local().format("%Y-%m-%dT%H:%M")
            ));
        }
        return Ok(When::At(at.timestamp_millis()));
    }
    let plain = [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|f| NaiveDateTime::parse_from_str(t, f).ok());
    match plain {
        Some(at) => {
            sane(at.year(), text)?;
            match tz.from_local_datetime(&at) {
                LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => {
                    Ok(When::At(t.timestamp_millis()))
                }
                LocalResult::None => told(format!(
                    "There is no {} in {tz}: the clocks go forward past it. Give another time.",
                    at.format("%Y-%m-%d %H:%M")
                )),
            }
        }
        None => told(format!(
            "{} is not a time. Write 2026-12-28T09:00 for that time in {tz}, \
             2026-12-28T09:00:00+03:00 for one with its offset, or 2026-12-28 for a day.",
            crate::text::quoted(text, 60)
        )),
    }
}

fn sane(year: i32, text: &str) -> Result<()> {
    if (1970..=2200).contains(&year) {
        Ok(())
    } else {
        told(format!(
            "{} is out of range.",
            crate::text::quoted(text, 60)
        ))
    }
}

/// A moment; a day stands for its start.
pub fn moment(text: &str, tz: Tz) -> Result<i64> {
    Ok(match parse(text, tz, false)? {
        When::Day(day) => day_start(day, tz),
        When::At(ms) => ms,
    })
}

/// The end of a range; a day stands for its end.
pub fn until(text: &str, tz: Tz) -> Result<i64> {
    Ok(match parse(text, tz, false)? {
        When::Day(day) => day_start(next_day(day), tz),
        When::At(ms) => ms,
    })
}

/// A span in words, with the day of the week: `Mon 28 Dec 2026, 09:00–09:30`.
pub fn span(start: i64, end: i64, tz: Tz) -> String {
    let (s, e) = (local(start, tz), local(end, tz));
    let day = "%a %-d %b %Y";
    if s.date_naive() == e.date_naive() {
        if start == end {
            return format!("{}, {}", s.format(day), s.format("%H:%M"));
        }
        // An hour that comes twice in autumn.
        if s.offset().fix() != e.offset().fix() {
            return format!(
                "{}, {} {}–{} {}",
                s.format(day),
                s.format("%H:%M"),
                s.format("%Z"),
                e.format("%H:%M"),
                e.format("%Z")
            );
        }
        format!(
            "{}, {}–{}",
            s.format(day),
            s.format("%H:%M"),
            e.format("%H:%M")
        )
    } else {
        format!(
            "{}, {} – {}, {}",
            s.format(day),
            s.format("%H:%M"),
            e.format(day),
            e.format("%H:%M")
        )
    }
}

/// Whole days in words, `last` included: `Mon 28 – Wed 30 Dec 2026, all day`.
pub fn days(first: NaiveDate, last: NaiveDate) -> String {
    if first == last {
        format!("{}, all day", first.format("%a %-d %b %Y"))
    } else {
        format!(
            "{} – {}, all day",
            first.format("%a %-d %b %Y"),
            last.format("%a %-d %b %Y")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BERLIN: Tz = chrono_tz::Europe::Berlin;

    fn at(text: &str, tz: Tz, named: bool) -> String {
        match parse(text, tz, named) {
            Ok(When::At(ms)) => rfc3339(ms, tz),
            Ok(When::Day(d)) => d.to_string(),
            Err(Fail::Told(why)) => why,
            Err(e) => format!("{e:?}"),
        }
    }

    #[test]
    fn times_are_read_on_the_persons_clock() {
        assert_eq!(
            at("2026-12-28T09:00", BERLIN, false),
            "2026-12-28T09:00:00+01:00"
        );
        assert_eq!(
            at("2026-07-28 09:00", BERLIN, false),
            "2026-07-28T09:00:00+02:00"
        );
        assert_eq!(
            at("2026-12-28T09:00:00+03:00", BERLIN, false),
            "2026-12-28T07:00:00+01:00"
        );
        assert_eq!(
            at("2026-12-28T09:00Z", BERLIN, true),
            "2026-12-28T10:00:00+01:00"
        );
        assert_eq!(at("2026-12-28", BERLIN, false), "2026-12-28");
        assert!(at("tomorrow at nine", BERLIN, false).contains("is not a time"));
        assert!(at("0026-12-28T09:00", BERLIN, false).contains("out of range"));
    }

    #[test]
    fn summer_time_does_not_move_a_meeting() {
        // Named zone, winter's offset in July: refused, not moved by an hour.
        assert!(
            at("2027-07-01T09:00:00+01:00", BERLIN, true).contains("Europe/Berlin is at +02:00")
        );
        assert_eq!(
            at("2027-07-01T09:00:00+02:00", BERLIN, true),
            "2027-07-01T09:00:00+02:00"
        );
        // 02:30 is skipped in spring, and comes twice in autumn: the first.
        assert!(at("2027-03-28T02:30", BERLIN, false).contains("clocks go forward"));
        assert_eq!(
            at("2027-10-31T02:30", BERLIN, false),
            "2027-10-31T02:30:00+02:00"
        );
    }

    #[test]
    fn a_day_starts_after_midnight_where_the_clock_skips_it() {
        let cairo = chrono_tz::Africa::Cairo;
        // Egypt goes to summer time at midnight on the last Friday of April.
        let start = day_start(NaiveDate::from_ymd_opt(2026, 4, 24).unwrap(), cairo);
        assert_eq!(rfc3339(start, cairo), "2026-04-24T01:00:00+03:00");
        // A day of 23 hours ends where the next one starts.
        let day = NaiveDate::from_ymd_opt(2027, 3, 28).unwrap();
        assert_eq!(
            day_start(next_day(day), BERLIN) - day_start(day, BERLIN),
            23 * 3_600_000
        );
    }

    #[test]
    fn spans_name_the_day_of_the_week() {
        let t = |s| moment(s, BERLIN).unwrap();
        assert_eq!(
            span(t("2026-12-28T09:00"), t("2026-12-28T09:30"), BERLIN),
            "Mon 28 Dec 2026, 09:00–09:30"
        );
        assert_eq!(
            span(t("2026-12-28T22:00"), t("2026-12-29T01:00"), BERLIN),
            "Mon 28 Dec 2026, 22:00 – Tue 29 Dec 2026, 01:00"
        );
    }
}
