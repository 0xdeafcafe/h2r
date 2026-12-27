//! Pure Rtl helpers: RtlCompareMemoryUlong, RtlTimeFieldsToTime and
//! RtlTimeToTimeFields.
use crate::{
    Action, Core,
    abi::{Args, Value},
    ord,
};
use runtime::{Guest, GuestFault, guest::Access};

const HNS_PER_MS: u64 = 10_000;
const MS_PER_DAY: u64 = 86_400_000;
const HNS_PER_DAY: u64 = HNS_PER_MS * MS_PER_DAY;
/// TIME_FIELDS: Year, Month, Day, Hour, Minute, Second, Milliseconds, Weekday.
const TIME_FIELDS_SIZE: usize = 16;

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}
fn month_days(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if leap(year) => 29,
        _ => 28,
    }
}
/// Leap years in 1..=`year`.
fn leaps_through(year: u64) -> u64 {
    year / 4 - year / 100 + year / 400
}
/// Days from 1601-01-01 to the first of `month` in `year`.
fn days_before(year: u32, month: u32) -> u64 {
    let year = year as u64;
    let mut days = (year - 1601) * 365 + leaps_through(year - 1) - leaps_through(1600);
    for m in 1..month {
        days += month_days(year as u32, m) as u64;
    }
    days
}

/// `TIME_FIELDS`: eight little-endian `CSHORT`s in guest memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TimeFields {
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millisecond: u16,
    weekday: u16,
}

impl TimeFields {
    fn from_bytes(raw: [u8; TIME_FIELDS_SIZE]) -> Self {
        let field = |i: usize| u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
        Self {
            year: field(0),
            month: field(1),
            day: field(2),
            hour: field(3),
            minute: field(4),
            second: field(5),
            millisecond: field(6),
            weekday: field(7),
        }
    }

    fn to_bytes(self) -> [u8; TIME_FIELDS_SIZE] {
        let mut raw = [0u8; TIME_FIELDS_SIZE];
        let fields = [
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.millisecond,
            self.weekday,
        ];
        for (slot, value) in raw.chunks_exact_mut(2).zip(fields) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        raw
    }

    /// The 100 ns ticks since 1601-01-01 these fields name, or `None` when a
    /// field is out of range. Fields are signed `CSHORT`s; the weekday is
    /// ignored.
    fn to_time(self) -> Option<u64> {
        let signed = |v: u16| v as i16 as i32;
        let (year, month, day) = (signed(self.year), signed(self.month), signed(self.day));
        let (hour, minute) = (signed(self.hour), signed(self.minute));
        let (second, ms) = (signed(self.second), signed(self.millisecond));
        let valid = year >= 1601
            && (1..=12).contains(&month)
            && day >= 1
            && day <= month_days(year as u32, month as u32) as i32
            && (0..24).contains(&hour)
            && (0..60).contains(&minute)
            && (0..60).contains(&second)
            && (0..1000).contains(&ms);
        if !valid {
            return None;
        }
        let days = days_before(year as u32, month as u32) + (day - 1) as u64;
        let millis = ((hour as u64 * 60 + minute as u64) * 60 + second as u64) * 1000 + ms as u64;
        Some(days * HNS_PER_DAY + millis * HNS_PER_MS)
    }

    /// The fields of `time` ticks since 1601-01-01 (the weekday from the
    /// day count: 1601-01-01 is a Monday).
    fn from_time(time: u64) -> Self {
        let mut days = time / HNS_PER_DAY;
        let millis = time % HNS_PER_DAY / HNS_PER_MS;
        let weekday = ((days + 1) % 7) as u16;
        let mut year = 1601 + (days / 366) as u32;
        // days / 366 never overshoots; step forward to the right year.
        while days >= days_before(year + 1, 1) {
            year += 1;
        }
        days -= days_before(year, 1);
        let mut month = 1;
        while days >= month_days(year, month) as u64 {
            days -= month_days(year, month) as u64;
            month += 1;
        }
        Self {
            year: year as u16,
            month: month as u16,
            day: days as u16 + 1,
            hour: (millis / 3_600_000) as u16,
            minute: (millis / 60_000 % 60) as u16,
            second: (millis / 1000 % 60) as u16,
            millisecond: (millis % 1000) as u16,
            weekday,
        }
    }
}

/// GetLocalTime uses zero bias for the console's unconfigured time zone.
pub(super) fn calendar(time: u64) -> runtime::services::Calendar {
    let t = TimeFields::from_time(time);
    [t.year, t.month, t.day, t.hour, t.minute, t.second]
}

impl Core {
    pub(crate) fn rtl_call(&mut self, memory: &mut Guest, a: &Args) -> Result<Action, GuestFault> {
        match a.export.ordinal {
            ord::RTL_COMPARE_MEMORY_ULONG => {
                // RtlCompareMemoryUlong(Source, Length, Pattern): the number of
                // leading bytes, in whole ULONGs, equal to Pattern. Source must
                // be 4-aligned and a trailing partial ULONG is ignored.
                let (source, length, pattern) = (a.get(0), a.get(1), a.get(2));
                if source % 4 != 0 {
                    return Ok(Action::Stop("RtlCompareMemoryUlong unaligned source"));
                }
                let words = length / 4;
                memory.check(source, (words * 4) as usize, Access::Read, 1)?;
                let mut matched = 0;
                while matched < words && memory.u32(source.wrapping_add(matched * 4))? == pattern {
                    matched += 1;
                }
                Ok(Action::value(matched * 4))
            }
            ord::RTL_TIME_FIELDS_TO_TIME => {
                memory.check(a.get(1), 8, Access::Write, 1)?;
                let fields = TimeFields::from_bytes(memory.read(a.get(0))?);
                // Out-of-range fields fail, writing nothing.
                let Some(time) = fields.to_time() else {
                    return Ok(Action::value(0));
                };
                memory.write(a.get(1), time.to_le_bytes())?;
                Ok(Action::value(1))
            }
            ord::RTL_TIME_TO_TIME_FIELDS => {
                memory.check(a.get(1), TIME_FIELDS_SIZE, Access::Write, 1)?;
                let time = i64::from_le_bytes(memory.read(a.get(0))?);
                if time < 0 {
                    return Ok(Action::Stop(
                        "RtlTimeToTimeFields of a negative time unverified",
                    ));
                }
                memory.write(a.get(1), TimeFields::from_time(time as u64).to_bytes())?;
                Ok(Action::Complete(Value::Void))
            }
            _ => Ok(Action::Stop("unrouted service case")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH_1970: u64 = 116_444_736_000_000_000;
    const EPOCH_2000: u64 = 125_911_584_000_000_000;

    fn fields(year: u16, month: u16, day: u16, hour: u16, minute: u16, second: u16, ms: u16) -> TimeFields {
        TimeFields {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millisecond: ms,
            weekday: 0,
        }
    }

    #[test]
    fn the_epoch_is_zero_and_a_monday() {
        assert_eq!(fields(1601, 1, 1, 0, 0, 0, 0).to_time(), Some(0));
        let back = TimeFields::from_time(0);
        assert_eq!(back, TimeFields { weekday: 1, ..fields(1601, 1, 1, 0, 0, 0, 0) });
    }

    #[test]
    fn known_instants_convert_both_ways() {
        assert_eq!(fields(1970, 1, 1, 0, 0, 0, 0).to_time(), Some(EPOCH_1970));
        assert_eq!(fields(2000, 1, 1, 0, 0, 0, 0).to_time(), Some(EPOCH_2000));
        // 1970-01-01 was a Thursday, 2000-01-01 a Saturday.
        assert_eq!(TimeFields::from_time(EPOCH_1970).weekday, 4);
        assert_eq!(TimeFields::from_time(EPOCH_2000).weekday, 6);
        let ticks = EPOCH_2000 + 59 * HNS_PER_DAY + (13 * 3600 + 5 * 60 + 9) * 10_000_000 + 250 * HNS_PER_MS;
        let leap_day = TimeFields::from_time(ticks);
        assert_eq!((leap_day.year, leap_day.month, leap_day.day), (2000, 2, 29));
        assert_eq!(
            (leap_day.hour, leap_day.minute, leap_day.second, leap_day.millisecond),
            (13, 5, 9, 250)
        );
        assert_eq!(leap_day.to_time(), Some(ticks));
    }

    #[test]
    fn century_leap_rules_hold() {
        // 1900 and 2100 are not leap years; 2000 and 2400 are.
        assert_eq!(fields(1900, 2, 29, 0, 0, 0, 0).to_time(), None);
        assert_eq!(fields(2100, 2, 29, 0, 0, 0, 0).to_time(), None);
        assert!(fields(2000, 2, 29, 0, 0, 0, 0).to_time().is_some());
        assert!(fields(2400, 2, 29, 0, 0, 0, 0).to_time().is_some());
        let before = fields(2100, 2, 28, 23, 59, 59, 999).to_time().unwrap();
        let next = TimeFields::from_time(before + HNS_PER_MS);
        assert_eq!((next.year, next.month, next.day), (2100, 3, 1));
        assert_eq!((next.hour, next.minute, next.second, next.millisecond), (0, 0, 0, 0));
    }

    #[test]
    fn out_of_range_fields_name_no_time() {
        for bad in [
            fields(1600, 1, 1, 0, 0, 0, 0),
            fields(2000, 0, 1, 0, 0, 0, 0),
            fields(2000, 13, 1, 0, 0, 0, 0),
            fields(2000, 1, 0, 0, 0, 0, 0),
            fields(2000, 4, 31, 0, 0, 0, 0),
            fields(2000, 1, 1, 24, 0, 0, 0),
            fields(2000, 1, 1, 0, 60, 0, 0),
            fields(2000, 1, 1, 0, 0, 60, 0),
            fields(2000, 1, 1, 0, 0, 0, 1000),
            // CSHORT fields are signed: 0x8000 and above are negative.
            fields(0x8000, 1, 1, 0, 0, 0, 0),
            fields(2000, 1, 1, 0xffff, 0, 0, 0),
        ] {
            assert_eq!(bad.to_time(), None, "{bad:?}");
        }
    }

    #[test]
    fn the_weekday_field_is_ignored_on_input() {
        let a = fields(2012, 6, 15, 1, 2, 3, 4);
        let b = TimeFields { weekday: 0x7777, ..a };
        assert_eq!(a.to_time(), b.to_time());
    }

    #[test]
    fn bytes_round_trip_little_endian() {
        let f = TimeFields {
            year: 0x07d0,
            month: 2,
            day: 29,
            hour: 13,
            minute: 5,
            second: 9,
            millisecond: 250,
            weekday: 2,
        };
        let raw = f.to_bytes();
        assert_eq!(&raw[..4], &[0xd0, 0x07, 0x02, 0x00]);
        assert_eq!(TimeFields::from_bytes(raw), f);
    }

    #[test]
    fn every_day_in_a_leap_cycle_round_trips() {
        let start = fields(1996, 1, 1, 0, 0, 0, 0).to_time().unwrap();
        for day in 0..(366 + 365 * 3 + 366) {
            let ticks = start + day as u64 * HNS_PER_DAY + 12 * HNS_PER_MS;
            assert_eq!(TimeFields::from_time(ticks).to_time(), Some(ticks), "day {day}");
        }
    }
}
