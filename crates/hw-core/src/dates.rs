//! Partial dates (birthdays without a year), recurring date rules, ages and zodiac signs.

use jiff::civil::{Date, Weekday};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// A calendar date whose year may be unknown, e.g. a birthday you know only as "12 March".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialDate {
    pub year: Option<i16>,
    pub month: i8,
    pub day: i8,
}

impl PartialDate {
    pub fn new(year: Option<i16>, month: i8, day: i8) -> Result<Self> {
        let d = PartialDate { year, month, day };
        d.validate()?;
        Ok(d)
    }

    pub fn validate(&self) -> Result<()> {
        if !(1..=12).contains(&self.month) {
            return Err(Error::Invalid(format!(
                "month {} is out of range",
                self.month
            )));
        }
        // With no year, Feb 29 is allowed; with a year it must be a leap year.
        let probe_year = self.year.unwrap_or(2000);
        if !(1..=9999).contains(&probe_year) {
            return Err(Error::Invalid(format!("year {probe_year} is out of range")));
        }
        Date::new(probe_year, self.month, self.day)
            .map(|_| ())
            .map_err(|_| Error::Invalid(format!("{}-{} is not a valid day", self.month, self.day)))
    }

    pub fn to_date(&self) -> Option<Date> {
        Date::new(self.year?, self.month, self.day).ok()
    }
}

/// What to do with Feb 29 anniversaries in non-leap years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LeapDayRule {
    #[default]
    Feb28,
    Mar1,
}

/// The day a yearly month/day anniversary falls on in `year`.
pub fn anniversary_in_year(month: i8, day: i8, year: i16, rule: LeapDayRule) -> Result<Date> {
    if month == 2 && day == 29 && Date::new(year, 2, 29).is_err() {
        return Ok(match rule {
            LeapDayRule::Feb28 => Date::new(year, 2, 28)?,
            LeapDayRule::Mar1 => Date::new(year, 3, 1)?,
        });
    }
    Ok(Date::new(year, month, day)?)
}

/// Whole days from `from` to `to` (negative if `to` is earlier).
pub fn days_between(from: Date, to: Date) -> Result<i32> {
    Ok(from.until(to)?.get_days())
}

/// Age in whole years on `on`, if the birth year is known and `on` is not before the birth.
pub fn age_on(birth: PartialDate, on: Date, rule: LeapDayRule) -> Option<i32> {
    let year = birth.year?;
    let this_year = anniversary_in_year(birth.month, birth.day, on.year(), rule).ok()?;
    let mut age = on.year() as i32 - year as i32;
    if on < this_year {
        age -= 1;
    }
    (age >= 0).then_some(age)
}

/// A rule for a date that repeats every year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DateRule {
    /// The same month and day every year.
    Fixed { month: i8, day: i8 },
    /// E.g. the 2nd Sunday of May (`nth = 2`), or the last Monday of May (`nth = -1`).
    /// `weekday` counts from Monday = 0 to Sunday = 6.
    NthWeekday { month: i8, weekday: i8, nth: i8 },
}

impl DateRule {
    pub fn validate(&self) -> Result<()> {
        match *self {
            DateRule::Fixed { month, day } => PartialDate {
                year: None,
                month,
                day,
            }
            .validate(),
            DateRule::NthWeekday {
                month,
                weekday,
                nth,
            } => {
                if !(1..=12).contains(&month) {
                    return Err(Error::Invalid(format!("month {month} is out of range")));
                }
                Weekday::from_monday_zero_offset(weekday)
                    .map_err(|_| Error::Invalid(format!("weekday {weekday} is out of range")))?;
                if nth == 0 || !(-5..=5).contains(&nth) {
                    return Err(Error::Invalid(format!("occurrence {nth} is out of range")));
                }
                Ok(())
            }
        }
    }

    /// The date in `year`, or `None` if it doesn't exist that year (e.g. a 5th Monday).
    pub fn in_year(&self, year: i16, rule: LeapDayRule) -> Option<Date> {
        match *self {
            DateRule::Fixed { month, day } => anniversary_in_year(month, day, year, rule).ok(),
            DateRule::NthWeekday {
                month,
                weekday,
                nth,
            } => {
                let wd = Weekday::from_monday_zero_offset(weekday).ok()?;
                let first = Date::new(year, month, 1).ok()?;
                let d = first.nth_weekday_of_month(nth, wd).ok()?;
                (d.month() == month).then_some(d)
            }
        }
    }

    /// The first date on or after `from`. Looks up to 29 years ahead, which covers
    /// the full 28-year weekday cycle for rules such as "5th Friday of February".
    pub fn next_on_or_after(&self, from: Date, rule: LeapDayRule) -> Option<Date> {
        (0..29).find_map(|offset| {
            let year = from.year().checked_add(offset)?;
            self.in_year(year, rule).filter(|d| *d >= from)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zodiac {
    Aries,
    Taurus,
    Gemini,
    Cancer,
    Leo,
    Virgo,
    Libra,
    Scorpio,
    Sagittarius,
    Capricorn,
    Aquarius,
    Pisces,
}

/// Western (tropical) sign by the common date ranges.
pub fn western_zodiac(month: i8, day: i8) -> Option<Zodiac> {
    use Zodiac::*;
    // (month, first day of the sign that starts in that month, sign before, sign from that day)
    const STARTS: [(i8, i8, Zodiac, Zodiac); 12] = [
        (1, 20, Capricorn, Aquarius),
        (2, 19, Aquarius, Pisces),
        (3, 21, Pisces, Aries),
        (4, 20, Aries, Taurus),
        (5, 21, Taurus, Gemini),
        (6, 21, Gemini, Cancer),
        (7, 23, Cancer, Leo),
        (8, 23, Leo, Virgo),
        (9, 23, Virgo, Libra),
        (10, 23, Libra, Scorpio),
        (11, 22, Scorpio, Sagittarius),
        (12, 22, Sagittarius, Capricorn),
    ];
    let (_, start, before, after) = STARTS.iter().find(|s| s.0 == month)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    Some(if day >= *start { *after } else { *before })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn partial_dates() {
        assert!(PartialDate::new(None, 2, 29).is_ok());
        assert!(PartialDate::new(Some(2024), 2, 29).is_ok());
        assert!(PartialDate::new(Some(2023), 2, 29).is_err());
        assert!(PartialDate::new(None, 13, 1).is_err());
        assert!(PartialDate::new(None, 4, 31).is_err());
    }

    #[test]
    fn leap_day_anniversaries() {
        assert_eq!(
            anniversary_in_year(2, 29, 2026, LeapDayRule::Feb28).unwrap(),
            date(2026, 2, 28)
        );
        assert_eq!(
            anniversary_in_year(2, 29, 2026, LeapDayRule::Mar1).unwrap(),
            date(2026, 3, 1)
        );
        assert_eq!(
            anniversary_in_year(2, 29, 2028, LeapDayRule::Mar1).unwrap(),
            date(2028, 2, 29)
        );
    }

    #[test]
    fn ages() {
        let b = PartialDate::new(Some(2000), 12, 1).unwrap();
        assert_eq!(age_on(b, date(2026, 11, 30), LeapDayRule::Feb28), Some(25));
        assert_eq!(age_on(b, date(2026, 12, 1), LeapDayRule::Feb28), Some(26));
        assert_eq!(
            age_on(
                PartialDate::new(None, 12, 1).unwrap(),
                date(2026, 1, 1),
                LeapDayRule::Feb28
            ),
            None
        );
        let leap = PartialDate::new(Some(2004), 2, 29).unwrap();
        assert_eq!(
            age_on(leap, date(2026, 2, 28), LeapDayRule::Feb28),
            Some(22)
        );
        assert_eq!(age_on(leap, date(2026, 2, 28), LeapDayRule::Mar1), Some(21));
    }

    #[test]
    fn rules() {
        let mothers_day = DateRule::NthWeekday {
            month: 5,
            weekday: 6,
            nth: 2,
        };
        assert_eq!(
            mothers_day.in_year(2026, LeapDayRule::Feb28),
            Some(date(2026, 5, 10))
        );
        let last_monday_may = DateRule::NthWeekday {
            month: 5,
            weekday: 0,
            nth: -1,
        };
        assert_eq!(
            last_monday_may.in_year(2026, LeapDayRule::Feb28),
            Some(date(2026, 5, 25))
        );
        let fixed = DateRule::Fixed { month: 1, day: 15 };
        assert_eq!(
            fixed.next_on_or_after(date(2026, 11, 30), LeapDayRule::Feb28),
            Some(date(2027, 1, 15))
        );
        assert_eq!(
            fixed.next_on_or_after(date(2027, 1, 15), LeapDayRule::Feb28),
            Some(date(2027, 1, 15))
        );
        assert!(
            DateRule::NthWeekday {
                month: 5,
                weekday: 7,
                nth: 1
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn fifth_weekday_skips_years_without_one() {
        // A 5th Friday in February exists only in some leap years.
        let rule = DateRule::NthWeekday {
            month: 2,
            weekday: 4,
            nth: 5,
        };
        assert_eq!(rule.in_year(2026, LeapDayRule::Feb28), None);
        assert_eq!(
            rule.next_on_or_after(date(2026, 1, 1), LeapDayRule::Feb28),
            Some(date(2036, 2, 29))
        );
    }

    #[test]
    fn zodiac_boundaries() {
        assert_eq!(western_zodiac(3, 20), Some(Zodiac::Pisces));
        assert_eq!(western_zodiac(3, 21), Some(Zodiac::Aries));
        assert_eq!(western_zodiac(12, 31), Some(Zodiac::Capricorn));
        assert_eq!(western_zodiac(1, 19), Some(Zodiac::Capricorn));
        assert_eq!(western_zodiac(1, 20), Some(Zodiac::Aquarius));
        assert_eq!(western_zodiac(13, 1), None);
    }
}
