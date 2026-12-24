//! Local meeting notetaker: streams chunked transcripts into a timestamped Markdown file
//! under `<config dir>/notes/meeting-YYYY-MM-DD-HHMM.md` without typing into other apps.

use anyhow::{Context, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct MeetingNote {
    pub path: PathBuf,
    pub rel_display: String,
    pub started: Instant,
    pub words: usize,
}

fn local_timestamp_parts() -> (u16, u16, u16, u16, u16) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { GetLocalTime(&mut st) };
        (st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
    }
    #[cfg(unix)]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as libc::time_t)
            .unwrap_or(0);
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        unsafe { libc::localtime_r(&now, &mut tm) };
        (
            (tm.tm_year + 1900) as u16,
            (tm.tm_mon + 1) as u16,
            tm.tm_mday as u16,
            tm.tm_hour as u16,
            tm.tm_min as u16,
        )
    }
    #[cfg(not(any(windows, unix)))]
    {
        (2026, 1, 1, 0, 0)
    }
}

pub fn fmt_mmss(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

impl MeetingNote {
    pub fn create(config_path: &Path, platform: Option<&str>) -> Result<Self> {
        let dir = notes_dir(config_path);
        fs::create_dir_all(&dir)
            .with_context(|| format!("creating {}", dir.display()))?;

        let (y, m, d, hh, mm) = local_timestamp_parts();
        let mut filename = format!("meeting-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}.md");
        let mut path = dir.join(&filename);
        let mut suffix = 2u32;
        while path.exists() {
            filename = format!("meeting-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}-{suffix}.md");
            path = dir.join(&filename);
            suffix += 1;
        }

        let header = match platform.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => format!("# Meeting notes ({p}) - {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}\n\n"),
            None => format!("# Meeting notes - {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}\n\n"),
        };
        fs::write(&path, header).with_context(|| format!("writing {}", path.display()))?;

        Ok(Self {
            path,
            rel_display: format!("notes/{filename}"),
            started: Instant::now(),
            words: 0,
        })
    }

    pub fn append_segment(&mut self, offset_secs: u64, text: &str) -> Result<()> {
        self.append_labeled_segment(offset_secs, None, text)
    }

    pub fn append_labeled_segment(
        &mut self,
        offset_secs: u64,
        speaker: Option<&str>,
        text: &str,
    ) -> Result<()> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .with_context(|| format!("opening {}", self.path.display()))?;
        match speaker {
            Some(who) => writeln!(file, "- [{}] **{who}:** {trimmed}", fmt_mmss(offset_secs))?,
            None => writeln!(file, "- [{}] {trimmed}", fmt_mmss(offset_secs))?,
        }
        self.words += trimmed.split_whitespace().count();
        Ok(())
    }

    pub fn finish(&self) -> Result<()> {
        let elapsed = self.started.elapsed().as_secs();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .with_context(|| format!("opening {}", self.path.display()))?;
        writeln!(
            file,
            "\n---\nDuration: {} | Words: {}\n",
            fmt_mmss(elapsed),
            self.words
        )?;
        Ok(())
    }

    /// Appends a generated Markdown summary block at the end of an existing meeting note file.
    pub fn append_summary(path: &Path, summary_md: &str) -> Result<()> {
        let trimmed = summary_md.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        writeln!(file, "\n## AI Summary\n\n{trimmed}\n")?;
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct NoteSummary {
    pub filename: String,
    pub title: String,
    pub platform: Option<String>,
    pub words: usize,
    pub modified_unix: u64,
    pub path: PathBuf,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct NoteHit {
    pub filename: String,
    pub title: String,
    pub line_no: usize,
    pub score: usize,
    pub snippet: String,
}

pub fn notes_dir(config_path: &Path) -> PathBuf {
    let base = config_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    base.join("notes")
}

fn parse_title_and_platform(content: &str, fallback_name: &str) -> (String, Option<String>) {
    let first = content
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(fallback_name)
        .trim_start_matches('#')
        .trim();
    let platform = if let Some(rest) = first.strip_prefix("Meeting notes (") {
        rest.split(')').next().map(|s| s.trim().to_string())
    } else {
        None
    };
    (first.to_string(), platform)
}

/// Lists saved meeting Markdown files in `notes/`, newest first.
pub fn list_notes(config_path: &Path) -> Vec<NoteSummary> {
    let dir = notes_dir(config_path);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file()
            || !p
                .extension()
                .map(|e| e.eq_ignore_ascii_case("md"))
                .unwrap_or(false)
        {
            continue;
        }
        let filename = entry.file_name().to_string_lossy().into_owned();
        let modified_unix = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let content = fs::read_to_string(&p).unwrap_or_default();
        let (title, platform) = parse_title_and_platform(&content, &filename);
        let words = content.split_whitespace().count();
        out.push(NoteSummary {
            filename,
            title,
            platform,
            words,
            modified_unix,
            path: p,
        });
    }
    out.sort_by(|a, b| {
        b.modified_unix
            .cmp(&a.modified_unix)
            .then_with(|| b.filename.cmp(&a.filename))
    });
    out
}

/// Keyword-scored search across `notes/*.md`, returning highest-scoring lines first.
pub fn search_notes(config_path: &Path, query: &str, limit: usize) -> Vec<NoteHit> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for note in list_notes(config_path) {
        let Ok(content) = fs::read_to_string(&note.path) else {
            continue;
        };
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            let mut score = 0usize;
            for tok in &tokens {
                if lower.contains(tok.as_str()) {
                    score += 1;
                }
            }
            if score > 0 {
                if lower.contains(&query.trim().to_ascii_lowercase()) {
                    score += tokens.len();
                }
                hits.push(NoteHit {
                    filename: note.filename.clone(),
                    title: note.title.clone(),
                    line_no: idx + 1,
                    score,
                    snippet: trimmed.to_string(),
                });
            }
        }
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.line_no.cmp(&b.line_no)));
    hits.truncate(limit.clamp(1, 200));
    hits
}

/// Reads a single meeting Markdown note from `notes/`, with optional speaker filter ("You" / "Remote").
pub fn read_note(config_path: &Path, filename: &str, speaker: Option<&str>) -> Result<String> {
    let clean_name = filename.trim();
    let rel = Path::new(clean_name);
    let single_normal = matches!(
        rel.components().collect::<Vec<_>>().as_slice(),
        [std::path::Component::Normal(_)]
    );
    let is_md = rel
        .extension()
        .map(|e| e.eq_ignore_ascii_case("md"))
        .unwrap_or(false);
    if clean_name.is_empty()
        || !single_normal
        || !is_md
        || clean_name.contains(':')
        || clean_name.chars().any(char::is_control)
    {
        anyhow::bail!("invalid meeting note filename '{filename}'");
    }
    let dir = notes_dir(config_path);
    let base = fs::canonicalize(&dir).with_context(|| format!("missing {}", dir.display()))?;
    let path = fs::canonicalize(base.join(clean_name))
        .with_context(|| format!("reading {clean_name}"))?;
    if !path.starts_with(&base) {
        anyhow::bail!("meeting note escapes notes directory");
    }
    let content = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let Some(spk) = speaker.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(content);
    };
    let needle = format!("**{spk}:**").to_ascii_lowercase();
    let lines: Vec<&str> = content
        .lines()
        .filter(|l| l.starts_with('#') || l.to_ascii_lowercase().contains(&needle))
        .collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_searches_meeting_notes() {
        let dir = std::env::temp_dir().join(format!("grim-notes-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = dir.join("grim.toml");
        let mut n = MeetingNote::create(&cfg, Some("Google Meet")).unwrap();
        n.append_labeled_segment(12, Some("You"), "Deploy the Vulkan build today")
            .unwrap();
        n.append_labeled_segment(25, Some("Remote"), "Sounds good, push release tag")
            .unwrap();

        let listed = list_notes(&cfg);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].platform.as_deref(), Some("Google Meet"));

        let hits = search_notes(&cfg, "vulkan release", 10);
        assert_eq!(hits.len(), 2);

        let only_you = read_note(&cfg, &listed[0].filename, Some("You")).unwrap();
        assert!(only_you.contains("Vulkan build"));
        assert!(!only_you.contains("push release tag"));

        assert!(read_note(&cfg, "secret.txt", None).is_err());
        assert!(read_note(&cfg, "../secret.md", None).is_err());
        assert!(read_note(&cfg, "note.md:stream", None).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
