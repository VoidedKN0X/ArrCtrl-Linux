// SPDX-License-Identifier: GPL-3.0-only
//! Number, size and time formatting shared by the screens (Format.kt). Sizes are binary (KB = 1024)
//! but labelled the familiar way. Times are Unix seconds; dates are shown in the phone's time zone.

use gtk::glib;

use crate::i18n::{f, t};

pub fn now() -> i64 {
    glib::real_time() / 1_000_000
}

pub fn bytes(n: i64) -> String {
    if n < 1024 {
        return format!("{} B", n.max(0));
    }
    let units = ["KB", "MB", "GB", "TB", "PB"];
    let mut d = n as f64 / 1024.0;
    let mut i = 0;
    while d >= 1024.0 && i < units.len() - 1 {
        d /= 1024.0;
        i += 1;
    }
    let s = if d >= 100.0 { format!("{:.0} {}", d, units[i]) } else { format!("{:.1} {}", d, units[i]) };
    decimal(&s)
}

/// Uses the phone's decimal separator (a comma in Dutch, French and German).
pub fn decimal(s: &str) -> String {
    if matches!(crate::i18n::language(), "nl" | "fr" | "de") { s.replace('.', ",") } else { s.to_string() }
}

pub fn speed(bps: i64) -> String {
    if bps <= 0 { "0 B/s".into() } else { format!("{}/s", bytes(bps)) }
}

/// Seconds → "2h 5m", "4m 10s"; None for unknown or effectively infinite (qBittorrent uses 8640000).
pub fn eta(seconds: Option<i64>) -> Option<String> {
    let s = seconds?;
    if !(0..8_640_000).contains(&s) {
        return None;
    }
    let (d, h, m, sec) = (s / 86_400, (s % 86_400) / 3600, (s % 3600) / 60, s % 60);
    let (dd, hh, mm, ss) = (t("d"), t("h"), t("m"), t("s"));
    Some(if d > 0 {
        format!("{d}{dd} {h}{hh}")
    } else if h > 0 {
        format!("{h}{hh} {m}{mm}")
    } else if m > 0 {
        format!("{m}{mm} {sec}{ss}")
    } else {
        format!("{sec}{ss}")
    })
}

/// Duration in seconds → "3d 4h" style (for "Active for", "Seeding for").
pub fn duration(seconds: i64) -> String {
    eta(Some(seconds.clamp(0, 8_639_999))).unwrap_or_default()
}

/// Radarr/Sonarr "timeleft" ("1.02:03:04" or "02:03:04") → seconds.
pub fn arr_time_left(raw: Option<&str>) -> Option<i64> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let (days, rest) = match (raw.find('.'), raw.find(':')) {
        (Some(dot), Some(colon)) if dot < colon => (raw[..dot].parse::<i64>().ok()?, &raw[dot + 1..]),
        _ => (0, raw),
    };
    let rest = rest.split('.').next()?;
    let parts: Vec<i64> = rest.split(':').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return None;
    }
    Some(days * 86_400 + parts[0] * 3600 + parts[1] * 60 + parts[2])
}

pub fn ratio(r: Option<f64>) -> String {
    match r {
        Some(r) if r >= 0.0 => decimal(&format!("{r:.2}")),
        _ => "–".into(),
    }
}

pub fn percent(p: f64) -> String {
    format!("{:.0}%", (p * 100.0).clamp(0.0, 100.0))
}

/// Sonarr episode code: S01E02.
pub fn episode(season: Option<i64>, episode: Option<i64>) -> Option<String> {
    Some(format!("S{:02}E{:02}", season?, episode?))
}

/// An ISO-8601 time from a server → Unix seconds.
pub fn instant(iso: Option<&str>) -> Option<i64> {
    let s = iso?.trim();
    if s.is_empty() {
        return None;
    }
    let dt = glib::DateTime::from_iso8601(s, Some(&glib::TimeZone::utc())).ok().or_else(|| {
        // A date without a time ("2024-05-01").
        glib::DateTime::from_iso8601(&format!("{s}T00:00:00Z"), Some(&glib::TimeZone::utc())).ok()
    })?;
    Some(dt.to_unix())
}

pub fn local(ts: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ts).ok()
}

fn fmt_local(ts: i64, pattern: &str) -> String {
    local(ts).and_then(|d| d.format(pattern).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// "12 May 2025"
pub fn date(ts: i64) -> String {
    fmt_local(ts, "%e %b %Y")
}

/// "12 May 2025, 14:05"
pub fn date_time(ts: i64) -> String {
    fmt_local(ts, "%e %b %Y, %H:%M")
}

/// "14:05"
pub fn time(ts: i64) -> String {
    fmt_local(ts, "%H:%M")
}

/// "Mon 12 May"
pub fn day(ts: i64) -> String {
    fmt_local(ts, "%a %e %b")
}

/// "5 min ago", "3 h ago", "2 days ago"; future times as "in 5 min".
pub fn relative(ts: i64) -> String {
    let d = now() - ts;
    let a = d.abs();
    let (n, unit) = if a < 60 {
        return t("just now").into();
    } else if a < 3600 {
        (a / 60, "min")
    } else if a < 86_400 {
        (a / 3600, "h")
    } else if a < 30 * 86_400 {
        (a / 86_400, "d")
    } else {
        return date(ts);
    };
    let unit = match unit {
        "min" => t("min"),
        "h" => t("h"),
        _ => t("d"),
    };
    if d >= 0 { f("{a0} {a1} ago", &[("a0", &n), ("a1", &unit)]) } else { f("in {a0} {a1}", &[("a0", &n), ("a1", &unit)]) }
}

/// A release's age: "<1h", "5h", "3d", "2y".
pub fn age(hours: Option<f64>) -> Option<String> {
    let h = hours?;
    Some(if h < 1.0 {
        t("<1h").into()
    } else if h < 48.0 {
        f("{a0}h", &[("a0", &(h as i64))])
    } else if h < 24.0 * 365.0 {
        f("{a0}d", &[("a0", &((h / 24.0) as i64))])
    } else {
        f("{a0}y", &[("a0", &((h / 24.0 / 365.0) as i64))])
    })
}

/// Minutes → "1h 42m" (runtimes).
pub fn minutes(m: i64) -> String {
    if m >= 60 { format!("{}{} {}{}", m / 60, t("h"), m % 60, t("m")) } else { f("{a0} min", &[("a0", &m)]) }
}
