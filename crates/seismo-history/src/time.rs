//! Times in milliseconds since 1970-01-01 UTC, and the UTC calendar dates used in file
//! names. Local time is only for display; the app converts it.

/// Milliseconds since 1970-01-01 00:00 UTC.
pub type Millis = i64;

pub const SECOND: Millis = 1_000;
pub const MINUTE: Millis = 60 * SECOND;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

/// The current time from the system clock.
pub fn now() -> Millis {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        // A clock set before 1970.
        Err(_) => 0,
    }
}

/// The start of the minute, hour or day that `t` is in (UTC).
pub fn floor(t: Millis, step: Millis) -> Millis {
    t.div_euclid(step) * step
}

/// The UTC calendar date of `t`: (year, month 1-12, day 1-31).
pub fn civil_date(t: Millis) -> (i64, u32, u32) {
    // Howard Hinnant's days-to-civil algorithm, for the proleptic Gregorian calendar.
    let z = t.div_euclid(DAY) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The start of a UTC calendar date, the inverse of [`civil_date`].
pub fn from_civil(year: i64, month: u32, day: u32) -> Millis {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * DAY
}

/// `YYYYMMDD` for the UTC day of `t`.
pub fn day_stamp(t: Millis) -> String {
    let (y, m, d) = civil_date(t);
    format!("{y:04}{m:02}{d:02}")
}

/// `YYYYMMDDHH` for the UTC hour of `t`.
pub fn hour_stamp(t: Millis) -> String {
    let hour = floor(t, DAY);
    let h = (t - hour) / HOUR;
    format!("{}{h:02}", day_stamp(t))
}

/// Reads a stamp made by [`day_stamp`] (8 digits) or [`hour_stamp`] (10 digits) back
/// into the time it starts at.
pub fn parse_stamp(stamp: &str) -> Option<Millis> {
    if !(stamp.len() == 8 || stamp.len() == 10) || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i64 = stamp[0..4].parse().ok()?;
    let month: u32 = stamp[4..6].parse().ok()?;
    let day: u32 = stamp[6..8].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let start = from_civil(year, month, day);
    // Reject dates such as 20261231 written as 20261131, which would roll over.
    if civil_date(start) != (year, month, day) {
        return None;
    }
    if stamp.len() == 8 {
        return Some(start);
    }
    let hour: i64 = stamp[8..10].parse().ok()?;
    (hour < 24).then_some(start + hour * HOUR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        // 2026-12-09 10:30:00 UTC.
        let t = 1_796_812_200_000;
        assert_eq!(civil_date(t), (2026, 12, 9));
        assert_eq!(day_stamp(t), "20261209");
        assert_eq!(hour_stamp(t), "2026120910");
        // Leap day.
        assert_eq!(civil_date(from_civil(2028, 2, 29)), (2028, 2, 29));
        // Before 1970.
        assert_eq!(civil_date(-1), (1969, 12, 31));
    }

    #[test]
    fn civil_dates_round_trip_for_every_day_of_many_years() {
        let mut t = from_civil(1999, 1, 1);
        let end = from_civil(2041, 1, 1);
        while t < end {
            let (y, m, d) = civil_date(t);
            assert_eq!(from_civil(y, m, d), t);
            t += DAY;
        }
    }

    #[test]
    fn stamps_parse_back_to_their_start() {
        let t = 1_796_812_200_000;
        assert_eq!(parse_stamp(&day_stamp(t)), Some(floor(t, DAY)));
        assert_eq!(parse_stamp(&hour_stamp(t)), Some(floor(t, HOUR)));
        for bad in [
            "",
            "2026120",
            "20261301",
            "20261131",
            "2026120924",
            "2026x209",
            "202612091",
        ] {
            assert_eq!(parse_stamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn floor_works_before_1970_too() {
        assert_eq!(floor(-1, MINUTE), -MINUTE);
        assert_eq!(floor(MINUTE + 5, MINUTE), MINUTE);
    }
}
