use std::time::{SystemTime, UNIX_EPOCH};

/// Breaks a Unix timestamp (seconds) into `(year, month, day, hour, minute, second)` in UTC.
pub fn unix_secs_to_utc_parts(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = (rem / 3_600) as u32;
    let min = ((rem % 3_600) / 60) as u32;
    let sec = (rem % 60) as u32;

    // Howard Hinnant's civil-from-days algorithm (epoch 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    (year, m as u32, d as u32, hour, min, sec)
}

pub fn format_iso8601_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, m, d, hh, mm, ss) = unix_secs_to_utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

pub fn format_filename_template(template: &str, time: SystemTime, id: &str) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, m, d, hh, mm, ss) = unix_secs_to_utc_parts(secs);
    let date_str = format!("{y:04}-{m:02}-{d:02}");
    let time_str = format!("{hh:02}-{mm:02}-{ss:02}");

    let rendered = template
        .replace("{date}", &date_str)
        .replace("{time}", &time_str)
        .replace("{id}", id);

    let sanitized: String = rendered
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    if sanitized.trim().is_empty() {
        format!("{date_str}_{time_str}_{id}")
    } else {
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn formats_iso8601_and_template() {
        // 2026-12-23T14:00:00Z = 1798034400
        let t = UNIX_EPOCH + Duration::from_secs(1_798_034_400);
        assert_eq!(format_iso8601_utc(t), "2026-12-23T14:00:00Z");
        assert_eq!(
            format_filename_template("{date}_{time}_{id}", t, "01"),
            "2026-12-23_14-00-00_01"
        );
    }
}
