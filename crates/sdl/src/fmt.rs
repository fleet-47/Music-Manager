//! Plain-text helpers for sizes and dates (counts are `sdl_core::words`).

/// A size in decimal units with one decimal: `0 B`, `950 B`, `4.2 GB`.
#[must_use]
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0;
    let mut scale = 1_u64;
    while n >= scale.saturating_mul(1_000) && unit < UNITS.len().saturating_sub(1) {
        scale = scale.saturating_mul(1_000);
        unit = unit.saturating_add(1);
    }
    let name = UNITS.get(unit).copied().unwrap_or("TB");
    if unit == 0 {
        return format!("{n} {name}");
    }
    let whole = n.checked_div(scale).unwrap_or(0);
    let tenth = n
        .checked_rem(scale)
        .and_then(|rest| rest.checked_mul(10))
        .and_then(|rest| rest.checked_div(scale))
        .unwrap_or(0);
    format!("{whole}.{tenth} {name}")
}

/// Now, in seconds since the Unix epoch.
#[must_use]
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// How long ago `at` was at `now`, both in seconds since the Unix epoch, as a line reads it:
/// `just now`, `5 m ago`, `3 h ago`, `2 d ago`.
#[must_use]
pub fn ago(at: u64, now: u64) -> String {
    let secs = now.saturating_sub(at);
    match secs {
        0..60 => "just now".to_owned(),
        60..3_600 => format!("{} m ago", secs / 60),
        3_600..86_400 => format!("{} h ago", secs / 3_600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_in_words() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1_000), "1.0 KB");
        assert_eq!(bytes(4_250_000_000), "4.2 GB");
        assert_eq!(bytes(u64::MAX), "18446744.0 TB");
    }

    #[test]
    fn a_time_ago_is_in_the_largest_whole_unit() {
        let now: u64 = 1_795_000_000;
        assert_eq!(ago(now.saturating_sub(30), now), "just now");
        assert_eq!(ago(now.saturating_sub(300), now), "5 m ago");
        assert_eq!(ago(now.saturating_sub(10_805), now), "3 h ago");
        assert_eq!(ago(now.saturating_sub(172_800), now), "2 d ago");
        // A time after now is now.
        assert_eq!(ago(now.saturating_add(10), now), "just now");
    }
}
