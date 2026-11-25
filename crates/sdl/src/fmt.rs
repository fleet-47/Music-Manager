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

/// A day as it reads on a destination's line: `12/11`. Empty when it cannot be told.
#[must_use]
pub fn day(at: u64) -> String {
    use chrono::TimeZone as _;
    i64::try_from(at)
        .ok()
        .and_then(|secs| chrono::Local.timestamp_opt(secs, 0).single())
        .map_or_else(String::new, |when| when.format("%d/%m").to_string())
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
    fn a_day_is_day_and_month() {
        let shown = day(1_795_000_000);
        assert_eq!(shown.len(), "12/11".len(), "{shown}");
        assert_eq!(shown.matches('/').count(), 1);
    }
}
