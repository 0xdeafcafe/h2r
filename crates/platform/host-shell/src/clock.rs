//! The time of day where this machine is.

/// Seconds the clock here is ahead of UTC at the Unix time `at`, in seconds.
/// 0 where the time zone can't be asked for.
pub fn ahead(at: u64) -> i64 {
    let Some((year, month, day, hour, minute)) = local(at * 1000) else { return 0 };
    let minutes = (days(year, month, day) * 24 + i64::from(hour)) * 60 + i64::from(minute);
    (minutes - (at / 60) as i64) * 60
}

/// The days from 1 January 1970 to a day of the calendar.
fn days(year: i64, month: u32, day: u32) -> i64 {
    // Counted from 1 March, so that a leap day is a year's last.
    let year = if month <= 2 { year - 1 } else { year };
    let since_march = i64::from((month + 9) % 12);
    let day_of_year = (153 * since_march + 2) / 5 + i64::from(day) - 1;
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + day_of_year - 719_468
}

/// The local calendar day and time of Unix milliseconds: `(year, month 1-12,
/// day, hour, minute)`. `None` where the time zone can't be asked for.
pub fn local(ms: u64) -> Option<(i64, u32, u32, u32, u32)> {
    #[cfg(any(unix, windows))]
    {
        let t = libc::time_t::try_from(ms / 1000).ok()?;
        // SAFETY: a tm is plain numbers and a pointer, all zero before the
        // call below writes the whole of it.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both point at what they say, for the call.
        #[cfg(unix)]
        let read = !unsafe { libc::localtime_r(&t, &mut tm) }.is_null();
        // SAFETY: as above.
        #[cfg(windows)]
        let read = unsafe { libc::localtime_s(&mut tm, &t) } == 0;
        if !read {
            return None;
        }
        Some((i64::from(tm.tm_year) + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let at = js_sys::Date::new(&(ms as f64).into());
        Some((i64::from(at.get_full_year()), at.get_month() + 1, at.get_date(), at.get_hours(), at.get_minutes()))
    }
    #[cfg(not(any(unix, windows, target_arch = "wasm32")))]
    {
        let _ = ms;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_from_the_start_of_1970() {
        assert_eq!([days(1970, 1, 1), days(1969, 12, 31), days(2000, 3, 1), days(2026, 12, 27)], [0, -1, 11_017, 20_814]);
    }

    #[test]
    fn a_time_zone_is_within_a_day_of_utc() {
        let ahead = ahead(1_798_329_600);
        assert!(ahead.abs() <= 14 * 3600 && ahead % 900 == 0, "{ahead}");
    }
}
