// SPDX-License-Identifier: GPL-3.0-or-later

//! Dates of the clock of the machine, and the conversion of counters to time.

use core::fmt::{Display, Formatter, Result};

/// The number of nanoseconds in one second.
pub const SECOND: u64 = 1_000_000_000;

/// The days from the 1st of March of the year 0 to 1970-01-01.
const DAYS_TO_1970: u64 = 719_468;

/// The registers of the clock of a PC (CMOS), as the kernel read them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registers {
    /// Register 0x00.
    pub second: u8,
    /// Register 0x02.
    pub minute: u8,
    /// Register 0x04.
    pub hour: u8,
    /// Register 0x07.
    pub day: u8,
    /// Register 0x08.
    pub month: u8,
    /// Register 0x09, only the last two digits.
    pub year: u8,
    /// Register 0x32, the first two digits of the year.
    pub century: u8,
    /// Register 0x0b, which says how to read the others.
    pub format: u8,
}

/// A date and a time in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl Registers {
    /// Returns the date. Returns `None` when the numbers are not a date, for
    /// example because the machine has no clock.
    #[must_use]
    pub fn date(self) -> Option<Date> {
        let binary = self.format & 0x04 != 0;
        let number = |register: u8| {
            let (tens, ones) = (register >> 4, register & 0x0f);
            match (binary, tens, ones) {
                (true, ..) => Some(register),
                (false, 0..=9, 0..=9) => Some(tens.wrapping_mul(10).wrapping_add(ones)),
                _ => None,
            }
        };
        let hour = if self.format & 0x02 != 0 {
            number(self.hour)?
        } else {
            // The highest bit is 1 in the afternoon. The first hour is 12.
            let hour = number(self.hour & 0x7f)? % 12;
            let afternoon = self.hour & 0x80 != 0;
            hour.wrapping_add(if afternoon { 12 } else { 0 })
        };
        let century = u16::from(number(self.century)?);
        let date = Date {
            year: century
                .wrapping_mul(100)
                .wrapping_add(number(self.year)?.into()),
            month: number(self.month)?,
            day: number(self.day)?,
            hour,
            minute: number(self.minute)?,
            second: number(self.second)?,
        };
        let correct = (1970..10_000).contains(&date.year)
            && (1..=12).contains(&date.month)
            && (1..=31).contains(&date.day)
            && date.hour < 24
            && date.minute < 60
            && date.second < 60;
        correct.then_some(date)
    }
}

impl Date {
    /// Returns the seconds since 1970-01-01 00:00:00 UTC.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "the year has 4 digits, so no number is near a limit"
    )]
    pub fn unix_seconds(self) -> u64 {
        // The year starts with March here. Then the day that only some years
        // have is the last one, and one formula is correct for all months.
        let (year, month) = match (u64::from(self.year), u64::from(self.month)) {
            (year, month @ ..=2) => (year - 1, month + 9),
            (year, month) => (year, month - 3),
        };
        let leap_days = year / 4 - year / 100 + year / 400;
        let day_of_year = (153 * month + 2) / 5 + u64::from(self.day) - 1;
        let days = 365 * year + leap_days + day_of_year - DAYS_TO_1970;
        let hours = days * 24 + u64::from(self.hour);
        let minutes = hours * 60 + u64::from(self.minute);
        minutes * 60 + u64::from(self.second)
    }
}

impl Display for Date {
    fn fmt(&self, formatter: &mut Formatter) -> Result {
        write!(
            formatter,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// How fast a counter of the machine counts.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    /// Nanoseconds for each count, as a number with 32 bits after the point.
    nanoseconds: u64,
    counts_in_second: u64,
}

impl Rate {
    /// Makes a rate from the counts in one second. Returns `None` for zero.
    #[must_use]
    pub const fn new(counts_in_second: u64) -> Option<Self> {
        match (SECOND << 32).checked_div(counts_in_second) {
            Some(nanoseconds) => Some(Self {
                nanoseconds,
                counts_in_second,
            }),
            None => None,
        }
    }

    /// Returns how far the counter counts in this time. The result is never more
    /// than the real number.
    #[must_use]
    pub fn counts(self, nanoseconds: u64) -> u64 {
        let counts = u128::from(nanoseconds).saturating_mul(self.counts_in_second.into());
        let counts = counts.checked_div(SECOND.into()).unwrap_or(0);
        u64::try_from(counts).unwrap_or(u64::MAX)
    }

    /// Returns the time that the counter needs for `counts`. The result is
    /// never more than the real time.
    #[must_use]
    pub fn nanoseconds(self, counts: u64) -> u64 {
        let time = u128::from(counts).saturating_mul(self.nanoseconds.into()) >> 32;
        u64::try_from(time).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString;

    use super::{Rate, Registers, SECOND};

    /// 24 hours, and two decimal digits in each byte. Almost all PCs use this.
    const USUAL: u8 = 0x02;

    /// 2026-12-29 09:12:33
    const DATE: Registers = Registers {
        second: 0x33,
        minute: 0x12,
        hour: 0x09,
        day: 0x29,
        month: 0x12,
        year: 0x26,
        century: 0x20,
        format: USUAL,
    };

    // The expected seconds in these tests come from the command `date`.

    #[test]
    fn date_has_its_text_and_its_seconds() {
        let date = DATE.date().unwrap();
        assert_eq!(date.to_string(), "2026-12-29 09:12:33");
        assert_eq!(date.unix_seconds(), 1_798_535_553);
    }

    #[test]
    fn leap_years_have_one_more_day() {
        let seconds = |century, year, month, day| {
            let registers = Registers {
                century,
                year,
                month,
                day,
                second: 0,
                minute: 0,
                hour: 0,
                format: USUAL,
            };
            registers.date().unwrap().unix_seconds()
        };
        assert_eq!(seconds(0x19, 0x70, 0x01, 0x01), 0);
        assert_eq!(seconds(0x20, 0x00, 0x03, 0x01), 951_868_800);
        assert_eq!(seconds(0x20, 0x24, 0x02, 0x29), 1_709_164_800);
        assert_eq!(seconds(0x21, 0x00, 0x03, 0x01), 4_107_542_400);
    }

    #[test]
    fn clock_with_binary_numbers_gives_the_same_date() {
        let registers = Registers {
            second: 33,
            minute: 12,
            hour: 9,
            day: 29,
            month: 12,
            year: 26,
            century: 20,
            format: USUAL | 0x04,
        };
        assert_eq!(registers.date(), DATE.date());
    }

    #[test]
    #[expect(clippy::string_slice, reason = "a test stops at a wrong text")]
    fn clock_with_12_hours_gives_the_hour_of_the_day() {
        let hour = |hour| {
            let format = 0;
            let date = Registers {
                hour,
                format,
                ..DATE
            }
            .date()
            .unwrap();
            date.to_string()[11..13].to_string()
        };
        assert_eq!(hour(0x12), "00"); // 12 at night
        assert_eq!(hour(0x01), "01");
        assert_eq!(hour(0x92), "12"); // 12 at noon
        assert_eq!(hour(0x91), "23");
    }

    #[test]
    fn numbers_that_are_not_a_date_are_refused() {
        let none = Registers {
            second: 0xff,
            minute: 0xff,
            hour: 0xff,
            day: 0xff,
            month: 0xff,
            year: 0xff,
            century: 0xff,
            format: 0xff,
        };
        assert_eq!(none.date(), None);
        for wrong in [
            Registers {
                month: 0x13,
                ..DATE
            },
            Registers {
                month: 0x00,
                ..DATE
            },
            Registers { day: 0x00, ..DATE },
            Registers { day: 0x32, ..DATE },
            Registers { hour: 0x24, ..DATE },
            Registers {
                minute: 0x60,
                ..DATE
            },
            Registers {
                second: 0x0a,
                ..DATE
            },
            Registers {
                century: 0x18,
                ..DATE
            },
        ] {
            assert_eq!(wrong.date(), None, "{wrong:?}");
        }
    }

    #[test]
    fn counts_become_nanoseconds() {
        let rate = Rate::new(2_688_000_000).unwrap();
        assert_eq!(rate.nanoseconds(0), 0);
        assert_eq!(rate.nanoseconds(2_688), 999); // Never more than the real time
        let day = 24 * 60 * 60;
        let time = rate.nanoseconds(2_688_000_000 * day);
        assert!(time.abs_diff(day * SECOND) < 100_000, "{time}");
        assert!(Rate::new(0).is_none());
    }

    #[test]
    fn time_is_correct_after_100_years() {
        let years = 100 * 365 * 24 * 60 * 60;
        let rate = Rate::new(1_000_000_000).unwrap();
        assert_eq!(rate.nanoseconds(years * SECOND), years * SECOND);
    }

    #[test]
    fn nanoseconds_become_counts() {
        let rate = Rate::new(62_500_000).unwrap();
        assert_eq!(rate.counts(5_000_000), 312_500);
        assert_eq!(rate.counts(15), 0); // Never more than the real time
        assert_eq!(rate.counts(SECOND * SECOND), 62_500_000 * SECOND);
    }
}
