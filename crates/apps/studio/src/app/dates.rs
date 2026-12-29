//! Dates, times and sizes as the window says them, on this machine's clock.

/// Bytes as a file manager says them: `38.7 MB`.
pub fn size_line(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    timeline::host_clock::since_unix_epoch().as_secs()
}

/// "just now", "5 min ago", "3 h ago", "2 days ago" for what was done at
/// `at` when it is `now`.
pub fn ago(now: u64, at: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// The local calendar day and time of Unix milliseconds:
/// `(year, month 1-12, day, hour, minute)`.
pub fn local_time(ms: u64) -> (i64, u32, u32, u32, u32) {
    host_shell::clock::local(ms).unwrap_or_else(|| {
        // No time zone to ask for: the day and time at Greenwich.
        let secs = (ms / 1000) as i64;
        let rest = secs.rem_euclid(86_400);
        let (y, m, d) = civil(secs.div_euclid(86_400));
        (y, m, d, (rest / 3600) as u32, ((rest / 60) % 60) as u32)
    })
}

/// The civil date of days since 1970-01-01 (Howard Hinnant's algorithm).
pub(in crate::app) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `3 Dec 2026, 10:11`.
pub fn date_line(ms: u64) -> String {
    if ms == 0 {
        return "Unknown date".into();
    }
    let (y, m, d, h, min) = local_time(ms);
    format!("{d} {} {y}, {h:02}:{min:02}", MONTHS[(m as usize).clamp(1, 12) - 1])
}

/// The heading of the day a row falls in: `Today`, `Yesterday`, else
/// `Thursday 3 December` (with the year when it is not this one).
pub fn day_heading(ms: u64, now_ms: u64) -> String {
    if ms == 0 {
        return "Unknown date".into();
    }
    let day = |ms: u64| {
        let (y, m, d, ..) = local_time(ms);
        (y, m, d)
    };
    let (y, m, d) = day(ms);
    if (y, m, d) == day(now_ms) {
        return "Today".into();
    }
    if (y, m, d) == day(now_ms.saturating_sub(86_400_000)) {
        return "Yesterday".into();
    }
    const LONG: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    // 1970-01-01 was a Thursday.
    let days = civil_days(y, m, d);
    let weekday = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"][days.rem_euclid(7) as usize];
    let month = LONG[(m as usize).clamp(1, 12) - 1];
    if y == day(now_ms).0 {
        format!("{weekday} {d} {month}")
    } else {
        format!("{weekday} {d} {month} {y}")
    }
}

/// A time to come, as it is said after a word: `at 17:10` today, else
/// `Fri 1 Jan, 03:00`. Both are seconds since the epoch.
pub fn coming(at: u64, now: u64) -> String {
    let (y, m, d, h, min) = local_time(at * 1000);
    let (ny, nm, nd, ..) = local_time(now * 1000);
    if (y, m, d) == (ny, nm, nd) {
        return format!("at {h:02}:{min:02}");
    }
    let day = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][civil_days(y, m, d).rem_euclid(7) as usize];
    format!("{day} {d} {}, {h:02}:{min:02}", MONTHS[(m as usize).clamp(1, 12) - 1])
}

/// Seconds since the epoch of an ISO 8601 time with its offset
/// (`2027-01-01T02:00:00+00:00`, `2027-01-01T02:00:00.5Z`).
pub fn from_iso(text: &str) -> Option<u64> {
    let (day, time) = text.split_once('T')?;
    let mut ymd = day.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let (clock, offset) = time.split_at(time.find(['Z', '+', '-'])?);
    let mut hms = clock.split(':').map(|p| p.split('.').next().and_then(|p| p.parse::<i64>().ok()));
    let (h, min, s) = (hms.next()??, hms.next()??, hms.next().unwrap_or(Some(0))?);
    let east = match offset.split_at(1) {
        ("Z", _) => 0,
        (sign, rest) => {
            let mut parts = rest.split(':').map(|p| p.parse::<i64>().ok());
            let minutes = parts.next()?? * 60 + parts.next().unwrap_or(Some(0))?;
            if sign == "-" { -minutes } else { minutes }
        }
    };
    let days = civil_days(y, m as u32, d as u32);
    u64::try_from(days * 86_400 + h * 3600 + min * 60 + s - east * 60).ok()
}

/// Days since 1970-01-01 of a civil date.
pub(in crate::app) fn civil_days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Now, in Unix milliseconds.
pub fn now_ms() -> u64 {
    timeline::host_clock::since_unix_epoch().as_millis() as u64
}
