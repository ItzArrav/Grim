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
    pub fn create(config_path: &Path) -> Result<Self> {
        let base = config_path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let notes_dir = base.join("notes");
        fs::create_dir_all(&notes_dir)
            .with_context(|| format!("creating {}", notes_dir.display()))?;

        let (y, m, d, hh, mm) = local_timestamp_parts();
        let mut filename = format!("meeting-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}.md");
        let mut path = notes_dir.join(&filename);
        let mut suffix = 2u32;
        while path.exists() {
            filename = format!("meeting-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}-{suffix}.md");
            path = notes_dir.join(&filename);
            suffix += 1;
        }

        let header = format!("# Meeting notes - {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}\n\n");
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
