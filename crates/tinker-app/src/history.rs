//! Rows for the history panel.

use crate::run_state::format_ms;
use tinker_core::storage::HistoryEntry;

/// Rows shown in the panel.
pub const SHOWN: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRow {
    pub when: String,
    pub status: &'static str,
    pub ok: bool,
    pub duration: String,
    pub summary: String,
}

impl HistoryRow {
    pub fn new(entry: &HistoryEntry, now_ms: u64) -> Self {
        Self {
            when: relative_time(entry.time, now_ms),
            status: status_label(&entry.status),
            ok: entry.status == "ok",
            duration: format_ms(entry.duration_ms),
            summary: first_line(&entry.code, 80),
        }
    }

    /// One line for labels and tests.
    pub fn label(&self) -> String {
        format!(
            "{} · {} · {} · {}",
            self.summary, self.status, self.duration, self.when
        )
    }
}

pub fn status_label(status: &str) -> &'static str {
    match status {
        "ok" => "ok",
        "error" => "error",
        "exit" => "exited",
        "cancelled" => "cancelled",
        "timeout" => "timed out",
        "boot_error" => "boot error",
        _ => "failed",
    }
}

/// First line with content, ignoring the open tag, cut to `max` chars.
pub fn first_line(code: &str, max: usize) -> String {
    let code = code.trim_start();
    let code = code.strip_prefix("<?php").unwrap_or(code);
    let line = code
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(empty)");
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line.to_owned()
    }
}

pub fn relative_time(then_ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(then_ms) / 1000;
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_line_skips_open_tag_and_blanks() {
        assert_eq!(
            first_line("<?php\n\n  User::count();\nmore", 80),
            "User::count();"
        );
        assert_eq!(first_line("", 80), "(empty)");
        assert_eq!(first_line("abcdef", 4), "abc…");
    }

    #[test]
    fn relative_times() {
        let now = 10_000_000_000;
        assert_eq!(relative_time(now - 5_000, now), "just now");
        assert_eq!(relative_time(now - 120_000, now), "2 min ago");
        assert_eq!(relative_time(now - 7_200_000, now), "2 h ago");
        assert_eq!(relative_time(now - 3 * 86_400_000, now), "3 d ago");
        assert_eq!(relative_time(now + 1, now), "just now");
    }

    #[test]
    fn rows_describe_entries() {
        let entry = HistoryEntry {
            code: "<?php\n1 + 1".into(),
            time: 0,
            status: "boot_error".into(),
            duration_ms: 12.4,
            ..HistoryEntry::default()
        };
        let row = HistoryRow::new(&entry, 61_000);
        assert_eq!(row.label(), "1 + 1 · boot error · 12 ms · 1 min ago");
        assert!(!row.ok);
    }
}
