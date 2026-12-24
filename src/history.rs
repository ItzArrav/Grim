//! Dictation history + stats. One JSON object per line, stored next to the config file.
//! This is the only place dictated text is persisted (the audio is never kept unless wav_dir is set).

use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_ENTRIES: usize = 2000;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const DAY_MS: u64 = 86_400_000;

/// `history.jsonl` lives next to the config file (so a portable grim folder keeps its history).
pub fn default_path(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("history.jsonl"),
        _ => PathBuf::from("history.jsonl"),
    }
}

/// Rewrites the whole file from `entries` (newest first in memory; oldest first on disk).
pub fn save_all(path: &Path, entries_newest_first: &[HistoryEntry]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let mut out = String::new();
    for e in entries_newest_first.iter().rev() {
        if let Ok(s) = serde_json::to_string(e) {
            out.push_str(&s);
            out.push('\n');
        }
    }
    let tmp = path.with_extension("jsonl.tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, path)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub ts_ms: u64,
    pub text: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub audio_ms: u64,
    #[serde(default)]
    pub transcribe_ms: u64,
    #[serde(default)]
    pub model: String,
    /// Detected / configured language code from whisper ("en", "hi", ...).
    #[serde(default)]
    pub language: String,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn load(path: &Path) -> Vec<HistoryEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<HistoryEntry> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str::<HistoryEntry>(l) {
            Ok(e) => Some(e),
            Err(_) => None,
        })
        .collect();
    if entries.len() > MAX_ENTRIES {
        let drop_n = entries.len() - MAX_ENTRIES;
        entries.drain(..drop_n);
    }
    entries
}

/// Appends one entry, trimming the file to the newest `MAX_ENTRIES` when it grows past the cap.
pub fn append(path: &Path, entry: &HistoryEntry) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let line = serde_json::to_string(entry).unwrap_or_default();
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")?;
    drop(file);

    if std::fs::metadata(path).map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(false) {
        let entries = load(path);
        let mut out = String::new();
        for e in &entries {
            if let Ok(s) = serde_json::to_string(e) {
                out.push_str(&s);
                out.push('\n');
            }
        }
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, path)?;
    }
    Ok(())
}

// ------------------------------- stats -------------------------------

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub words_week: u64,
    /// Percent change vs. the previous 7 days (None when there is no baseline).
    pub words_delta_pct: Option<i32>,
    pub saved_secs_week: u64,
    pub saved_delta_pct: Option<i32>,
    pub avg_secs_30d: Option<f32>,
    /// Change in seconds per clip vs. the previous 30 days (negative = faster).
    pub avg_delta_secs: Option<f32>,
}

pub fn words(entry: &HistoryEntry) -> u64 {
    entry.text.split_whitespace().count() as u64
}

/// Typing at 40 wpm = 1.5 s/word, minus the time spent speaking the clip.
pub fn saved_secs(entry: &HistoryEntry) -> f64 {
    (words(entry) as f64 * 1.5 - entry.audio_ms as f64 / 1000.0).max(0.0)
}

fn pct_delta(cur: f64, prev: f64) -> Option<i32> {
    if prev <= 0.0 {
        None
    } else {
        Some(((cur - prev) / prev * 100.0).round() as i32)
    }
}

pub fn compute(entries: &[HistoryEntry], now_ms: u64) -> Stats {
    let week_start = now_ms.saturating_sub(7 * DAY_MS);
    let prev_week_start = now_ms.saturating_sub(14 * DAY_MS);
    let month_start = now_ms.saturating_sub(30 * DAY_MS);
    let prev_month_start = now_ms.saturating_sub(60 * DAY_MS);

    let mut words_week = 0u64;
    let mut words_prev = 0u64;
    let mut saved_week = 0.0f64;
    let mut saved_prev = 0.0f64;

    let mut cur_ms_sum = 0.0f64;
    let mut cur_n = 0u32;
    let mut prev_ms_sum = 0.0f64;
    let mut prev_n = 0u32;

    for e in entries {
        if e.ts_ms >= week_start {
            words_week += words(e);
            saved_week += saved_secs(e);
        } else if e.ts_ms >= prev_week_start {
            words_prev += words(e);
            saved_prev += saved_secs(e);
        }
        if e.ts_ms >= month_start {
            if e.transcribe_ms > 0 {
                cur_ms_sum += e.transcribe_ms as f64 / 1000.0;
                cur_n += 1;
            }
        } else if e.ts_ms >= prev_month_start && e.transcribe_ms > 0 {
            prev_ms_sum += e.transcribe_ms as f64 / 1000.0;
            prev_n += 1;
        }
    }

    let avg_secs_30d = (cur_n > 0).then(|| (cur_ms_sum / cur_n as f64) as f32);
    let avg_delta_secs = match (cur_n > 0, prev_n > 0) {
        (true, true) => Some(((cur_ms_sum / cur_n as f64) - (prev_ms_sum / prev_n as f64)) as f32),
        _ => None,
    };

    Stats {
        words_week,
        words_delta_pct: pct_delta(words_week as f64, words_prev as f64),
        saved_secs_week: saved_week.round() as u64,
        saved_delta_pct: pct_delta(saved_week, saved_prev),
        avg_secs_30d,
        avg_delta_secs,
    }
}

/// Seconds elapsed since local midnight (uses the Windows local clock; no chrono/time dependency).
fn seconds_since_local_midnight(_now_ms: u64) -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        // The local wall clock's time of day IS the time elapsed since local midnight.
        let mut st = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { GetLocalTime(&mut st) };
        let tod_ms = ((st.wHour as u64) * 3600 + (st.wMinute as u64) * 60 + st.wSecond as u64) * 1000
            + st.wMilliseconds as u64;
        tod_ms / 1000
    }
    #[cfg(unix)]
    {
        let secs = (_now_ms / 1000) as libc::time_t;
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        unsafe { libc::localtime_r(&secs, &mut tm) };
        (tm.tm_hour as u64) * 3600 + (tm.tm_min as u64) * 60 + (tm.tm_sec as u64)
    }
    #[cfg(not(any(windows, unix)))]
    {
        (_now_ms % DAY_MS) / 1000
    }
}

// ------------------------------- formatting -------------------------------

/// 18_000 -> "0:18", 102_000 -> "1:42"
pub fn fmt_clock(ms: u64) -> String {
    let secs = (ms as f64 / 1000.0).round() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Seconds -> "1.4 s" (one decimal, used by "Average response").
pub fn fmt_secs(secs: f32) -> String {
    if secs >= 10.0 {
        format!("{secs:.0} s")
    } else {
        format!("{secs:.1} s")
    }
}

/// "4218" -> "4,218"
pub fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let len = s.len();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 4320 -> "1h 12m", 125 -> "2m", 42 -> "42s"
pub fn fmt_duration_secs(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

/// Friendly relative time for list rows and history.
pub fn fmt_when(ts_ms: u64, now_ms: u64) -> String {
    let age = now_ms.saturating_sub(ts_ms);
    if age < 60_000 {
        "just now".into()
    } else if age < 3_600_000 {
        format!("{}m ago", age / 60_000)
    } else if age < DAY_MS {
        format!("{}h ago", age / 3_600_000)
    } else {
        let days = age / DAY_MS;
        if days == 1 {
            "yesterday".into()
        } else {
            format!("{days}d ago")
        }
    }
}

/// Day bucket label used in the history view.
pub fn day_label(ts_ms: u64, now_ms: u64) -> String {
    let age = now_ms.saturating_sub(ts_ms);
    let today_ms = seconds_since_local_midnight(now_ms) * 1000;
    if ts_ms >= now_ms.saturating_sub(today_ms) {
        "Today".into()
    } else if age < today_ms + DAY_MS {
        "Yesterday".into()
    } else if age < today_ms + 7 * DAY_MS {
        format!("{} days ago", ((age - today_ms) / DAY_MS) + 1)
    } else {
        "Earlier".into()
    }
}

/// Label + style hint for the language tag on a row.
pub fn lang_label(code: &str) -> (&'static str, u8) {
    // 0 = neutral, 1 = blue (English), 2 = rose (Hindi)
    match code {
        "en" => ("English", 1),
        "hi" => ("\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}", 2),
        _ => ("Auto", 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ts_ms: u64, text: &str, audio_ms: u64, transcribe_ms: u64) -> HistoryEntry {
        HistoryEntry {
            ts_ms,
            text: text.into(),
            app: "Slack".into(),
            audio_ms,
            transcribe_ms,
            model: "base-q5_1".into(),
            language: "en".into(),
        }
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(fmt_thousands(0), "0");
        assert_eq!(fmt_thousands(999), "999");
        assert_eq!(fmt_thousands(1000), "1,000");
        assert_eq!(fmt_thousands(4218), "4,218");
        assert_eq!(fmt_thousands(1234567), "1,234,567");
    }

    #[test]
    fn formats_durations() {
        assert_eq!(fmt_duration_secs(42), "42s");
        assert_eq!(fmt_duration_secs(125), "2m");
        assert_eq!(fmt_duration_secs(3600 + 52 * 60), "1h 52m");
    }

    #[test]
    fn stats_split_current_and_previous_week() {
        let now = 2_000_000_000_000u64;
        let entries = vec![
            entry(now - 1_000, "one two three four", 2000, 600),
            entry(now - 2_000, "five six", 1000, 400),
            // previous week: 18 words, so 6 this week is -67%
            entry(
                now - 8 * DAY_MS,
                "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen",
                3000,
                500,
            ),
        ];
        let s = compute(&entries, now);
        assert_eq!(s.words_week, 6);
        assert_eq!(s.words_delta_pct, Some(-67));
        assert!(s.avg_secs_30d.unwrap() > 0.4);
    }

    #[test]
    fn saved_time_is_never_negative() {
        // 1 word in a 30 second clip -> 0 saved, not negative
        let e = entry(1000, "hello", 30_000, 500);
        assert_eq!(saved_secs(&e), 0.0);
        // 20 words in 5 seconds -> 30 - 5 = 25s saved
        let e2 = entry(1000, &vec!["word"; 20].join(" "), 5_000, 500);
        assert!((saved_secs(&e2) - 25.0).abs() < 1e-6);
    }

    #[test]
    fn relative_time_strings() {
        let now = 1_000_000_000_000u64;
        assert_eq!(fmt_when(now - 5_000, now), "just now");
        assert_eq!(fmt_when(now - 120_000, now), "2m ago");
        assert_eq!(fmt_when(now - 7_200_000, now), "2h ago");
    }
}
