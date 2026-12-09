//! Number formatting for the UI, so every screen writes sizes and rates the same way.

/// Memory in megabytes with a thousands separator: `412 MB`, `2,914 MB`, `0.1 MB`.
/// Uses 1 MB = 1,048,576 bytes, like Task Manager.
pub fn memory(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 10.0 {
        return format!("{mb:.1} MB");
    }
    format!("{} MB", thousands(mb.round() as u64))
}

/// A transfer rate: `0 MB/s`, `0.4 MB/s`, `18.2 MB/s`, `120 MB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let mb = bytes_per_sec / 1_048_576.0;
    if mb < 0.05 {
        "0 MB/s".to_string()
    } else if mb < 100.0 {
        format!("{mb:.1} MB/s")
    } else {
        format!("{} MB/s", thousands(mb.round() as u64))
    }
}

/// The size of files on disk: `12 KB`, `3.1 MB`, `64 MB`.
pub fn size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB * KB {
        return format!("{} KB", (b / KB).ceil() as u64);
    }
    let mb = b / (KB * KB);
    if mb < 10.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{} MB", thousands(mb.round() as u64))
    }
}

/// A CPU share with one decimal: `0.0%`, `31.4%`.
pub fn percent(value: f64) -> String {
    format!("{:.1}%", value.clamp(0.0, 100.0))
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_048_576;

    #[test]
    fn memory_matches_the_mockup() {
        assert_eq!(memory(412 * MB), "412 MB");
        assert_eq!(memory(2914 * MB), "2,914 MB");
        assert_eq!(memory(MB / 10), "0.1 MB");
        assert_eq!(memory(1_234_567 * MB), "1,234,567 MB");
    }

    #[test]
    fn sizes_use_kilobytes_below_a_megabyte() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(1), "1 KB");
        assert_eq!(size(12_423), "13 KB");
        assert_eq!(size(3 * MB + MB / 10), "3.1 MB");
        assert_eq!(size(64 * MB), "64 MB");
    }

    #[test]
    fn rates_round_small_values_to_zero() {
        assert_eq!(rate(0.0), "0 MB/s");
        assert_eq!(rate(1000.0), "0 MB/s");
        assert_eq!(rate(0.4 * MB as f64), "0.4 MB/s");
        assert_eq!(rate(1500.0 * MB as f64), "1,500 MB/s");
    }

    #[test]
    fn percent_has_one_decimal_and_stays_in_range() {
        assert_eq!(percent(31.44), "31.4%");
        assert_eq!(percent(-1.0), "0.0%");
        assert_eq!(percent(120.0), "100.0%");
    }
}
