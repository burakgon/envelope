//! Moving a series as far as one of its events was moved. Its rule may name the
//! day it began on ("every Wednesday", "on the second Tuesday"): that has to go
//! along, or all but the first event would stay where they were.

use chrono::{Datelike, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;
use envelope_ical::{Event, EventTime, ExpandOptions, TzContext};

use super::{in_form, wall};

/// What the event of a series on the day `from` becomes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moved {
    /// By the rule; the event itself may have been moved from there before.
    from: NaiveDate,
    to: NaiveDate,
    clock: TimeDelta,
}

impl Moved {
    /// The event that the series has on the day `from` went from `was` to `is`.
    pub(crate) fn new(from: NaiveDate, was: NaiveDateTime, is: NaiveDateTime) -> Moved {
        let to = from.checked_add_signed(is.date() - was.date());
        Moved {
            from,
            to: to.unwrap_or(from),
            clock: is.time() - was.time(),
        }
    }

    /// Whether the event is on another day now.
    pub(crate) fn to_another_day(self) -> bool {
        self.from != self.to
    }

    /// Moves the series `event`, which was `old` in the zone `tz`, along; its
    /// events are `length` long. `event` has the rule that it should have, and
    /// a start in the zone where it is planned now.
    pub(crate) fn series(mut self, old: &Event, event: &mut Event, length: TimeDelta, tz: Tz) {
        let form = event.start.clone();
        let rule = old.rrule.as_deref().unwrap_or_default();
        let kept = event.rrule.as_deref().unwrap_or_default() == rule;
        if kept && !rule.is_empty() {
            match self.rule(rule) {
                Some(followed) => event.rrule = Some(followed),
                // Then the days stay, and only the time changes.
                None => self.to = self.from,
            }
        }
        let new = event.rrule.clone().unwrap_or_default();
        let at = |day: NaiveDate, time: NaiveTime| later(day.and_time(time), self.clock);
        let first = wall(&old.start, tz);
        let start = at(self.start(first.date(), rule, &new), first.time());
        event.start = in_form(&form, start);
        event.end = in_form(&form, later(start, length));
        // The days that were taken out, and those that were added.
        for day in event.exdates.iter_mut().chain(event.rdates.iter_mut()) {
            let was = wall(day, tz);
            *day = in_form(&form, at(self.day(was.date(), rule, &new), was.time()));
        }
        if kept && let Some(last) = last_of(old, tz) {
            let last = in_form(&form, at(self.day(last.date(), rule, &new), last.time()));
            keep_until(event, &last, tz);
        }
    }

    /// The rule after the move. `None` when it cannot follow, as it names other
    /// days as well ("on the first workday").
    fn rule(self, rule: &str) -> Option<String> {
        let mut parts = Rule::of(rule);
        let (from, to) = (self.from, self.to);
        if from == to || !parts.names_days() {
            return Some(rule.to_owned());
        }
        match parts.get("FREQ")? {
            "WEEKLY" => {
                let mut days = parts.weekdays()?;
                let (old, new) = (from.weekday(), to.weekday());
                if old == new {
                    return Some(rule.to_owned());
                }
                // Two events must not become one.
                if days.contains(&new) {
                    return None;
                }
                *days.iter_mut().find(|day| **day == old)? = new;
                let days: Vec<&str> = days.into_iter().map(code).collect();
                parts.set("BYDAY", days.join(","));
            }
            freq @ ("MONTHLY" | "YEARLY") => {
                let yearly = freq == "YEARLY";
                if parts.names_day_of_month() {
                    match parts.place()?.follow(from, to)? {
                        Place::Nth(n, day) if parts.get("BYSETPOS").is_some() => {
                            parts.set("BYDAY", code(day).to_owned());
                            parts.set("BYSETPOS", n.to_string());
                        }
                        Place::Nth(n, day) => parts.set("BYDAY", format!("{n}{}", code(day))),
                        Place::Day(day) => parts.set("BYMONTHDAY", day.to_string()),
                    }
                }
                if let Some(month) = parts.get("BYMONTH")
                    && from.month() != to.month()
                {
                    if !yearly || month.parse() != Ok(from.month()) {
                        return None;
                    }
                    parts.set("BYMONTH", to.month().to_string());
                }
            }
            _ => return None,
        }
        let parts: Vec<String> = parts.0.iter().map(|(n, v)| format!("{n}={v}")).collect();
        Some(parts.join(";"))
    }

    /// The first day of the series, which began on `start`.
    fn start(self, start: NaiveDate, old: &str, new: &str) -> NaiveDate {
        let old_rule = Rule::of(old);
        let days = old_rule.weekdays().unwrap_or_default();
        let monday = old_rule.get("WKST").and_then(weekday);
        let monday = monday.unwrap_or(Weekday::Mon);
        // One of the others in its first week may be the first one now.
        let week = (1..7)
            .map(|n| plus(start, n))
            .take_while(|day| day.weekday() != monday)
            .filter(|day| days.contains(&day.weekday()));
        std::iter::once(start)
            .chain(week)
            .map(|day| self.day(day, old, new))
            .min()
            .unwrap_or(start)
    }

    /// Where the event on `day` goes in a series that had the rule `old` and
    /// has the rule `new` now.
    fn day(self, day: NaiveDate, old: &str, new: &str) -> NaiveDate {
        if self.from == self.to {
            return day;
        }
        let moved = plus(day, (self.to - self.from).num_days());
        let new = Rule::of(new);
        if let Some(days) = new.weekdays() {
            // Of several days a week only the one that was moved goes elsewhere.
            let several = Rule::of(old).weekdays().is_some_and(|days| days.len() > 1);
            if several && self.from.weekday() != self.to.weekday() && days.contains(&day.weekday())
            {
                return day;
            }
            let mut following = (0..7).map(|n| plus(moved, n));
            let next = following.find(|day| days.contains(&day.weekday()));
            return next.unwrap_or(moved);
        }
        let Some(place) = new.place() else {
            return moved;
        };
        // The second Tuesday comes before or after the second Wednesday: whichever is nearest.
        let month: Option<u32> = new.get("BYMONTH").and_then(|month| month.parse().ok());
        (-12..=12)
            .filter_map(|n| months_later(moved.with_day(1)?, n))
            .filter(|first| month.is_none_or(|month| first.month() == month))
            .filter_map(|first| place.in_month(first))
            .min_by_key(|day| (*day - moved).num_days().abs())
            .unwrap_or(moved)
    }
}

/// The parts of a repeat rule, in their order.
struct Rule(Vec<(String, String)>);

impl Rule {
    fn of(rule: &str) -> Rule {
        let upper = |text: &str| text.trim().to_ascii_uppercase();
        let parts = rule.split(';').filter_map(|part| part.split_once('='));
        Rule(parts.map(|(n, value)| (upper(n), upper(value))).collect())
    }

    fn get(&self, name: &str) -> Option<&str> {
        let part = self.0.iter().find(|(n, _)| n == name)?;
        Some(part.1.as_str())
    }

    fn set(&mut self, name: &str, value: String) {
        if let Some(part) = self.0.iter_mut().find(|(n, _)| n == name) {
            part.1 = value;
        }
    }

    /// Whether it says itself on which days it repeats, and does not leave
    /// that to the start of the series.
    fn names_days(&self) -> bool {
        self.names_day_of_month() || self.get("BYMONTH").is_some()
    }

    fn names_day_of_month(&self) -> bool {
        let parts = ["BYDAY", "BYMONTHDAY", "BYSETPOS", "BYWEEKNO", "BYYEARDAY"];
        parts.iter().any(|name| self.get(name).is_some())
    }

    /// The days of a weekly rule, if it names them and nothing else.
    fn weekdays(&self) -> Option<Vec<Weekday>> {
        let others = ["BYMONTH", "BYMONTHDAY", "BYSETPOS", "BYWEEKNO", "BYYEARDAY"];
        if self.get("FREQ") != Some("WEEKLY") || others.iter().any(|n| self.get(n).is_some()) {
            return None;
        }
        let days = self.get("BYDAY")?.split(',');
        days.map(|day| weekday(day.trim())).collect()
    }

    /// The day of a rule that repeats on one day of a month.
    fn place(&self) -> Option<Place> {
        let one_month = || self.get("BYMONTH")?.parse::<u32>().ok();
        match self.get("FREQ")? {
            "MONTHLY" => {}
            "YEARLY" if one_month().is_some() => {}
            _ => return None,
        }
        if self.get("BYWEEKNO").is_some() || self.get("BYYEARDAY").is_some() {
            return None;
        }
        match (
            self.get("BYDAY"),
            self.get("BYMONTHDAY"),
            self.get("BYSETPOS"),
        ) {
            // "2TU", or "TU" with a position of 2.
            (Some(day), None, position) => {
                let (n, day) = day.split_at_checked(day.len().checked_sub(2)?)?;
                let n = match (n, position) {
                    ("", Some(position)) => position,
                    (n, None) => n,
                    _ => return None,
                };
                Some(Place::Nth(n.parse().ok()?, weekday(day)?))
            }
            (None, Some(day), None) => Some(Place::Day(day.parse().ok()?)),
            _ => None,
        }
    }
}

/// A day in every month.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    /// The second Tuesday; -1 is the last one.
    Nth(i32, Weekday),
    /// The 15th; -1 is the last day.
    Day(i32),
}

impl Place {
    /// This place, which `from` has in its month, for `to`.
    fn follow(self, from: NaiveDate, to: NaiveDate) -> Option<Place> {
        let nth = |day: NaiveDate| day.day0() as i32 / 7 + 1;
        let ends = |day: NaiveDate, n: i64| plus(day, n).month() != day.month();
        match self {
            Place::Nth(n, weekday)
                if weekday == from.weekday() && (n == nth(from) || n == -1 && ends(from, 7)) =>
            {
                // The last one stays the last if it can; a fifth one is always the last.
                let last = if n == -1 { ends(to, 7) } else { nth(to) > 4 };
                Some(Place::Nth(if last { -1 } else { nth(to) }, to.weekday()))
            }
            Place::Day(-1) if ends(from, 1) && ends(to, 1) => Some(self),
            Place::Day(day) if day == from.day() as i32 || day == -1 && ends(from, 1) => {
                Some(Place::Day(to.day() as i32))
            }
            _ => None,
        }
    }

    /// The day with this place in the month that begins on `first`, if it has one.
    fn in_month(self, first: NaiveDate) -> Option<NaiveDate> {
        let last = months_later(first, 1)?.pred_opt()?;
        match self {
            Place::Nth(-1, weekday) => {
                let back = last.weekday().days_since(weekday);
                Some(plus(last, -i64::from(back)))
            }
            Place::Nth(n, weekday) => {
                let n = u8::try_from(n).ok()?;
                NaiveDate::from_weekday_of_month_opt(first.year(), first.month(), weekday, n)
            }
            Place::Day(-1) => Some(last),
            Place::Day(day) => first.with_day(u32::try_from(day).ok()?),
        }
    }
}

/// When the last event of a series with an end begins, on the clocks of `tz`.
fn last_of(series: &Event, tz: Tz) -> Option<NaiveDateTime> {
    let rule = series.rrule.as_deref()?.to_ascii_uppercase();
    if !rule.contains("UNTIL=") {
        return None;
    }
    let start = envelope_ical::to_utc(&series.start, &TzContext::new(), tz);
    // Whatever ends later than in twenty years does not have to be exact.
    let end = start.checked_add_months(Months::new(240))?;
    let last = days_of(series, start, end, tz).pop()?;
    Some(wall(&last, tz))
}

/// The start of each event of a series, with those that were taken out.
fn days_of(
    series: &Event,
    start: chrono::DateTime<Utc>,
    end: chrono::DateTime<Utc>,
    tz: Tz,
) -> Vec<EventTime> {
    let mut plain = series.clone();
    plain.exdates.clear();
    plain.rdates.clear();
    let options = ExpandOptions::with_default_tz(tz);
    let found = envelope_ical::expand(&plain, &[], start, end, &TzContext::new(), &options);
    found
        .occurrences
        .into_iter()
        .map(|o| o.start_time)
        .collect()
}

/// Lets the end that the rule of `series` names be late enough for its `last`
/// event.
fn keep_until(series: &mut Event, last: &EventTime, tz: Tz) {
    let at = envelope_ical::to_utc(last, &TzContext::new(), tz);
    let Some(end) = at.checked_add_signed(TimeDelta::days(2)) else {
        return;
    };
    let same = |day: &EventTime| envelope_ical::to_utc(day, &TzContext::new(), tz) >= at;
    if days_of(series, at - TimeDelta::days(2), end, tz)
        .iter()
        .any(same)
    {
        return;
    }
    let until = match last {
        EventTime::Date { date } => date.format("%Y%m%d").to_string(),
        _ => at.format("%Y%m%dT%H%M%SZ").to_string(),
    };
    if let Some(rule) = &series.rrule {
        series.rrule = Some(super::rrule_with_until(rule, &until));
    }
}

const CODES: [(&str, Weekday); 7] = [
    ("MO", Weekday::Mon),
    ("TU", Weekday::Tue),
    ("WE", Weekday::Wed),
    ("TH", Weekday::Thu),
    ("FR", Weekday::Fri),
    ("SA", Weekday::Sat),
    ("SU", Weekday::Sun),
];

fn weekday(code: &str) -> Option<Weekday> {
    let found = CODES.iter().find(|(c, _)| *c == code)?;
    Some(found.1)
}

fn code(day: Weekday) -> &'static str {
    CODES[day.num_days_from_monday() as usize].0
}

fn plus(day: NaiveDate, days: i64) -> NaiveDate {
    day.checked_add_signed(TimeDelta::days(days)).unwrap_or(day)
}

fn later(time: NaiveDateTime, by: TimeDelta) -> NaiveDateTime {
    time.checked_add_signed(by).unwrap_or(time)
}

fn months_later(first: NaiveDate, months: i32) -> Option<NaiveDate> {
    let n = Months::new(months.unsigned_abs());
    if months < 0 {
        first.checked_sub_months(n)
    } else {
        first.checked_add_months(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn moved(from: &str, to: &str) -> Moved {
        let at = |text: &str| day(text).and_time(NaiveTime::MIN);
        Moved::new(day(from), at(from), at(to))
    }

    #[test]
    fn a_rule_follows_the_day_it_names() {
        // November 2026 begins on a Sunday: the 11th is its second Wednesday.
        for (rule, from, to, new) in [
            (
                "FREQ=WEEKLY;BYDAY=WE;COUNT=5",
                "2026-11-11",
                "2026-11-12",
                Some("FREQ=WEEKLY;BYDAY=TH;COUNT=5"),
            ),
            (
                "FREQ=WEEKLY;WKST=SU;BYDAY=WE",
                "2026-11-11",
                "2026-11-18",
                Some("FREQ=WEEKLY;WKST=SU;BYDAY=WE"),
            ),
            (
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
                "2026-11-11",
                "2026-11-12",
                Some("FREQ=WEEKLY;BYDAY=MO,TH,FR"),
            ),
            (
                "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
                "2026-11-11",
                "2026-11-12",
                None,
            ),
            (
                "FREQ=WEEKLY;INTERVAL=2",
                "2026-11-11",
                "2026-11-12",
                Some("FREQ=WEEKLY;INTERVAL=2"),
            ),
            (
                "FREQ=DAILY;COUNT=3",
                "2026-11-11",
                "2026-11-12",
                Some("FREQ=DAILY;COUNT=3"),
            ),
            (
                "FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR",
                "2026-11-11",
                "2026-11-12",
                None,
            ),
            (
                "FREQ=MONTHLY;BYDAY=2WE",
                "2026-11-11",
                "2026-11-12",
                Some("FREQ=MONTHLY;BYDAY=2TH"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=2WE",
                "2026-10-14",
                "2026-10-15",
                Some("FREQ=MONTHLY;BYDAY=3TH"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=WE;BYSETPOS=2",
                "2026-10-14",
                "2026-10-15",
                Some("FREQ=MONTHLY;BYDAY=TH;BYSETPOS=3"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=-1WE",
                "2026-11-25",
                "2026-11-26",
                Some("FREQ=MONTHLY;BYDAY=-1TH"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=-1WE",
                "2026-11-25",
                "2026-11-20",
                Some("FREQ=MONTHLY;BYDAY=3FR"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=4SA",
                "2026-11-28",
                "2026-11-29",
                Some("FREQ=MONTHLY;BYDAY=-1SU"),
            ),
            (
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1",
                "2026-11-02",
                "2026-11-03",
                None,
            ),
            (
                "FREQ=MONTHLY;BYMONTHDAY=15",
                "2026-11-15",
                "2026-11-16",
                Some("FREQ=MONTHLY;BYMONTHDAY=16"),
            ),
            (
                "FREQ=MONTHLY;BYMONTHDAY=-1",
                "2026-11-30",
                "2026-12-31",
                Some("FREQ=MONTHLY;BYMONTHDAY=-1"),
            ),
            (
                "FREQ=MONTHLY;BYMONTHDAY=1,15",
                "2026-11-15",
                "2026-11-16",
                None,
            ),
            (
                "FREQ=YEARLY;BYMONTH=11;BYMONTHDAY=30",
                "2026-11-30",
                "2026-12-01",
                Some("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=1"),
            ),
            (
                "FREQ=YEARLY;BYMONTH=11",
                "2026-11-30",
                "2026-12-01",
                Some("FREQ=YEARLY;BYMONTH=12"),
            ),
            ("FREQ=YEARLY;BYDAY=20MO", "2026-05-18", "2026-05-19", None),
            (
                "FREQ=YEARLY",
                "2026-11-30",
                "2026-12-01",
                Some("FREQ=YEARLY"),
            ),
        ] {
            assert_eq!(moved(from, to).rule(rule).as_deref(), new, "{rule} to {to}");
        }
    }

    #[test]
    fn a_series_begins_on_a_day_of_its_rule() {
        for (rule, start, from, to, new) in [
            // As far as the event that was moved.
            (
                "FREQ=WEEKLY;BYDAY=WE",
                "2026-11-04",
                "2026-11-18",
                "2026-11-17",
                "2026-11-03",
            ),
            // Of several days only that one goes elsewhere…
            (
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
                "2026-11-02",
                "2026-11-11",
                "2026-11-12",
                "2026-11-02",
            ),
            (
                "FREQ=WEEKLY;BYDAY=MO,TU,TH",
                "2026-11-02",
                "2026-11-12",
                "2026-11-13",
                "2026-11-02",
            ),
            (
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
                "2026-11-04",
                "2026-11-11",
                "2026-11-10",
                "2026-11-03",
            ),
            // …and another may be the first then.
            (
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
                "2026-11-04",
                "2026-11-11",
                "2026-11-15",
                "2026-11-06",
            ),
            // The second Wednesday was the 9th in September, the third Thursday the 17th.
            (
                "FREQ=MONTHLY;BYDAY=2WE",
                "2026-09-09",
                "2026-10-14",
                "2026-10-15",
                "2026-09-17",
            ),
            (
                "FREQ=MONTHLY;BYDAY=3TH",
                "2026-09-17",
                "2026-10-15",
                "2026-10-14",
                "2026-09-09",
            ),
            (
                "FREQ=MONTHLY;BYDAY=1MO",
                "2027-02-01",
                "2027-03-01",
                "2027-02-28",
                "2027-01-24",
            ),
            (
                "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH",
                "2024-11-28",
                "2026-11-26",
                "2026-11-27",
                "2024-11-22",
            ),
        ] {
            let moved = moved(from, to);
            let followed = moved.rule(rule).unwrap();
            let first = moved.start(day(start), rule, &followed);
            assert_eq!(
                first,
                day(new),
                "{rule} from {start}: {from} to {to}: {followed}"
            );
        }
    }
}
