use chrono::{
    DateTime, Datelike, Duration, FixedOffset, Local, NaiveDate, NaiveTime, SecondsFormat,
    TimeZone, Utc,
};

/// Current local time with sub-second precision removed (second precision).
pub fn now_secs() -> DateTime<FixedOffset> {
    let now = Local::now().with_nanosecond(0).unwrap_or_else(Local::now);
    now.fixed_offset()
}

use chrono::Timelike;

/// Today's local calendar date.
pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// Format a timestamp as RFC3339 at second precision, keeping the numeric
/// local offset (for example `2026-11-16T15:00:00+08:00`).
pub fn format_rfc3339(dt: &DateTime<FixedOffset>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, false)
}

/// Parse strict `YYYY-MM-DD`.
pub fn parse_date(input: &str) -> Option<NaiveDate> {
    let s = input.trim();
    if s.len() != 10 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// Parse strict `HH:MM` (24-hour clock).
pub fn parse_time(input: &str) -> Option<String> {
    let s = input.trim();
    if s.len() != 5 || s.as_bytes()[2] != b':' {
        return None;
    }
    if !s
        .as_bytes()
        .iter()
        .enumerate()
        .all(|(i, b)| i == 2 || b.is_ascii_digit())
    {
        return None;
    }
    let hour: u32 = s[0..2].parse().ok()?;
    let minute: u32 = s[3..5].parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    NaiveTime::from_hms_opt(hour, minute, 0)?;
    Some(s.to_string())
}

/// Parse RFC3339 timestamps. Accepts offsets and `Z`.
pub fn parse_rfc3339(input: &str) -> Option<DateTime<FixedOffset>> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(s).ok()
}

/// Convert a filesystem modification time to local RFC3339 with second precision.
pub fn system_time_to_local(ts: std::time::SystemTime) -> DateTime<FixedOffset> {
    let utc: DateTime<Utc> = ts.into();
    let local = Local.from_utc_datetime(&utc.naive_utc());
    local.with_nanosecond(0).unwrap_or(local).fixed_offset()
}

/// Unix milliseconds for filesystem timestamps.
pub fn system_time_to_millis(ts: std::time::SystemTime) -> i64 {
    match ts.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// Monday of the week containing `date`.
pub fn week_start(date: NaiveDate) -> NaiveDate {
    date - Duration::days(date.weekday().num_days_from_monday() as i64)
}

/// Sunday of the week containing `date`.
pub fn week_end(date: NaiveDate) -> NaiveDate {
    week_start(date) + Duration::days(6)
}

pub fn iso_week_number(date: NaiveDate) -> u32 {
    date.iso_week().week()
}

/// Human-friendly Chinese date used by the CLI.
pub fn format_date_cn(date: NaiveDate) -> String {
    let weekdays = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
    format!(
        "{} {}",
        date.format("%Y-%m-%d"),
        weekdays[date.weekday().num_days_from_monday() as usize]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn parse_strict_formats() {
        assert!(parse_date("2026-12-21").is_some());
        assert!(parse_date("2026-2-1").is_none());
        assert!(parse_date("2026-02-30").is_none());
        assert!(parse_date("today").is_none());
        assert_eq!(parse_time("09:05").as_deref(), Some("09:05"));
        assert!(parse_time("24:00").is_none());
        assert!(parse_time("9:05").is_none());
        assert!(parse_time("09:60").is_none());
        assert!(parse_rfc3339("2026-11-16T15:00:00+08:00").is_some());
        assert!(parse_rfc3339("2026-11-16T15:00:00Z").is_some());
        assert!(parse_rfc3339("2026-11-16").is_none());
    }

    #[test]
    fn week_maths() {
        let sunday = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        assert_eq!(
            week_start(sunday),
            NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
        );
        assert_eq!(week_end(sunday), sunday);
        let monday = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        assert_eq!(monday.weekday().num_days_from_monday(), 0);
        assert_eq!(iso_week_number(monday), monday.iso_week().week());
        assert_eq!(
            format_rfc3339(&parse_rfc3339("2026-11-16T15:00:00+08:00").unwrap()),
            "2026-11-16T15:00:00+08:00"
        );
    }
}
