//! State shared between the orchestrator (main loop), the tray icon, and the optional dashboard UI.
//!
//! The orchestrator is the single writer for config/history; the dashboard reads snapshots and sends
//! [`AppCommand`]s back. `ui_ctx` is `Some` only while the dashboard window is open, so state changes
//! cost nothing (no repaint, no UI memory) when the window is closed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crossbeam_channel::Sender;

use crate::asr;
use crate::config::Config;
use crate::history::{self, HistoryEntry, Stats};

/// Lock helper that survives a poisoned mutex (a panic in another thread must not take down dictation).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone)]
pub enum Phase {
    Idle,
    Recording { started: Instant },
    Meeting { started: Instant, words: usize },
    Transcribing { queued: usize },
}

impl Phase {
    pub fn is_recording(&self) -> bool {
        matches!(self, Phase::Recording { .. } | Phase::Meeting { .. })
    }

    pub fn is_meeting(&self) -> bool {
        matches!(self, Phase::Meeting { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Info,
    Error,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub seq: u64,
    pub text: String,
    pub kind: NoticeKind,
}

/// `history.jsonl` mirrored in memory for the UI, newest entry first.
pub struct HistoryStore {
    pub entries: Vec<HistoryEntry>,
    pub stats: Stats,
    pub rev: u64,
}

impl HistoryStore {
    pub fn load(path: &Path) -> Self {
        let mut entries = history::load(path);
        entries.reverse();
        if entries.len() > history::MAX_ENTRIES {
            entries.truncate(history::MAX_ENTRIES);
        }
        let stats = history::compute(&entries, history::now_ms());
        Self { entries, stats, rev: 1 }
    }

    /// Adds a new entry (newest first) and appends it to disk.
    pub fn push(&mut self, path: &Path, entry: HistoryEntry) {
        if let Err(e) = history::append(path, &entry) {
            eprintln!("[grim] history write failed: {e}");
        }
        self.entries.insert(0, entry);
        if self.entries.len() > history::MAX_ENTRIES {
            self.entries.truncate(history::MAX_ENTRIES);
        }
        self.recompute();
    }

    pub fn delete(&mut self, path: &Path, idx: usize) {
        if idx < self.entries.len() {
            self.entries.remove(idx);
            let _ = history::save_all(path, &self.entries);
            self.recompute();
        }
    }

    pub fn clear(&mut self, path: &Path) {
        self.entries.clear();
        let _ = history::save_all(path, &self.entries);
        self.recompute();
    }

    pub fn recompute(&mut self) {
        self.stats = history::compute(&self.entries, history::now_ms());
        self.rev += 1;
    }
}

/// One local speech model file the user can pick (discovered from `models/` + the configured path).
#[derive(Debug, Clone)]
pub struct ModelInfo {
    /// "base-q5_1"
    pub display: String,
    /// Absolute or config-relative filesystem path (for existence checks).
    pub path: PathBuf,
    /// What to write into `[model] path` in grim.toml.
    pub config_path: String,
    pub size_bytes: u64,
    pub blurb: String,
    pub ram: String,
}

impl ModelInfo {
    pub fn size_label(&self) -> String {
        if self.size_bytes == 0 {
            "missing".into()
        } else {
            fmt_size(self.size_bytes)
        }
    }

    pub fn subtitle(&self) -> String {
        if self.size_bytes == 0 {
            format!("{} \u{b7} not downloaded", self.blurb)
        } else if self.ram.is_empty() {
            self.blurb.clone()
        } else {
            format!("{} \u{b7} {} RAM", self.blurb, self.ram)
        }
    }

    /// "base-q5_1" -> "base" (used by "per clip - base")
    pub fn short_name(&self) -> &str {
        self.display.split('-').next().unwrap_or(&self.display)
    }
}

pub fn fmt_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= 1024.0 * MB {
        format!("{:.1} GB", bytes as f64 / (1024.0 * MB))
    } else {
        format!("{} MB", ((bytes as f64 + 512.0 * 1024.0) / MB).round() as u64)
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Blurb + RAM hint for a model file name. tiny/base/small are measured on this machine
/// (see README); the rest are estimates scaled from the file size.
fn model_hints(display: &str) -> (String, String) {
    let d = display.to_ascii_lowercase();
    if d.contains("parakeet") && d.contains("unified") {
        ("English only — live streaming + punctuation".into(), "~1.1 GB".into())
    } else if d.contains("parakeet") {
        ("English Conformer ASR".into(), "~1.1 GB".into())
    } else if d.contains("qwen3-asr") {
        ("30 languages (English + Hindi + Indian accents)".into(), "~1.2 GB".into())
    } else if d.contains("cohere-transcribe") {
        ("14 languages — high accuracy offline".into(), "~0.9 GB".into())
    } else if d.contains("tiny") {
        ("Fastest - weak Hindi".into(), "~188 MB".into())
    } else if d.contains("base") {
        ("Balanced English, passable Hindi".into(), "~260 MB".into())
    } else if d.contains("small") {
        ("Best Hindi & Hinglish - 4x slower here".into(), "~499 MB".into())
    } else if d.contains("turbo") {
        ("Multilingual Whisper at turbo speed".into(), "~1.0 GB".into())
    } else if d.contains("medium") {
        ("More accurate - slow on CPU".into(), "~1.1 GB (est.)".into())
    } else if d.contains("large") {
        ("Most accurate - very slow on CPU".into(), "~2.1 GB (est.)".into())
    } else {
        ("Local GGUF/Whisper speech model".into(), String::new())
    }
}

/// Lists every `*.gguf` and `*.bin` in `<config dir>/models`, plus the configured model even if it lives elsewhere.
pub fn discover_models(config_path: &Path, cfg: &Config) -> Vec<ModelInfo> {
    let dir = config_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let models_dir = dir.join("models");
    let current = cfg.model_path(config_path);

    let mut paths: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&models_dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.starts_with("silero-vad") {
                continue;
            }
            let is_model = p
                .extension()
                .map(|x| x.eq_ignore_ascii_case("gguf") || x.eq_ignore_ascii_case("bin"))
                .unwrap_or(false);
            if is_model && p.is_file() {
                paths.push(p);
            }
        }
    }
    if !paths.iter().any(|p| same_path(p, &current)) {
        paths.push(current.clone());
    }

    let mut out: Vec<ModelInfo> = paths
        .into_iter()
        .map(|p| {
            let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let display = asr::model_display_name(&p);
            let config_path = match p.strip_prefix(&models_dir) {
                Ok(rel) => format!("models/{}", rel.to_string_lossy().replace('\\', "/")),
                Err(_) => p.to_string_lossy().to_string(),
            };
            let (blurb, ram) = model_hints(&display);
            ModelInfo {
                display,
                path: p,
                config_path,
                size_bytes,
                blurb,
                ram,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.size_bytes
            .cmp(&b.size_bytes)
            .then_with(|| a.display.cmp(&b.display))
    });
    out
}

/// Requests the dashboard UI manager thread can receive.
#[derive(Debug, Clone, Copy)]
pub enum UiRequest {
    Open,
    /// Open directly to the Paste Last quick picker (restoring `target_hwnd` if pasted).
    OpenPasteLast(isize),
    /// Ask the dashboard to close itself (the UI then frees its memory).
    #[allow(dead_code)]
    Close,
}

/// Commands the orchestrator main loop reacts to (sent by the UI, tray, or second instance).
#[derive(Debug, Clone)]
pub enum AppCommand {
    /// Show the dashboard (also used when a second instance is launched).
    OpenUi,
    /// Start recording when idle, stop + transcribe when recording.
    Toggle,
    /// Start or stop continuous local meeting notes (streams to notes/*.md).
    ToggleMeeting,
    /// Fallback hotkey event from the dashboard window when it is focused.
    Hotkey(crate::hotkey::HotkeyEvent),
    /// Drop the current recording without transcribing.
    Cancel,
    /// Paste a chosen history entry back into `target_hwnd` (from Ctrl+Alt+V Paste Last).
    PasteInto(isize, String),
    /// Persist a new config, apply it live, and rebuild the model list.
    SaveConfig(Box<Config>),
    Quit,
}

pub struct Shared {
    pub config_path: PathBuf,
    pub history_path: PathBuf,
    pub phase: Mutex<Phase>,
    /// Smoothed microphone peak, written by the audio callback and read by the dashboard waveform.
    pub level: Arc<AtomicU32>,
    pub history: Mutex<HistoryStore>,
    pub config: Mutex<Config>,
    /// Bumped on every applied config change so the dashboard can resync its draft.
    pub config_rev: AtomicU64,
    pub models: Mutex<Vec<ModelInfo>>,
    pub notice: Mutex<Option<Notice>>,
    notice_seq: AtomicU64,
    /// `Some` only while the dashboard window exists.
    pub ui_ctx: Mutex<Option<eframe::egui::Context>>,
    pub ui_tx: Sender<UiRequest>,
    pub app_tx: Sender<AppCommand>,
    /// Tray thread id + pending tooltip/status, so the tray can be updated safely from any thread.
    pub tray_tid: AtomicU32,
    pub tray_tip: Mutex<String>,
    /// 0 = idle, 1 = listening (mic on), 2 = transcribing. Drives the tray icon badge.
    pub tray_status: AtomicU32,
    /// Wake channel for non-Windows tray thread updates.
    pub tray_wake: Mutex<Option<Sender<()>>>,
    /// Wake channel for the layered bottom pill overlay thread.
    pub overlay_tx: Mutex<Option<Sender<()>>>,
    /// Latest live partial transcript tail shown inside the floating pill while speaking.
    pub partial_text: Mutex<String>,
    /// Target foreground window handle captured when opening the Paste Last picker.
    pub picker_target_hwnd: Mutex<isize>,
    /// True when the active local model supports true live streaming while holding the key.
    pub live_streaming: Arc<AtomicBool>,
    /// Out-of-band session id cancelled via hotkey/short-clip/UI so cancel never drops on a full channel.
    pub cancel_session: Arc<AtomicU64>,
}

impl Shared {
    pub fn new(
        config_path: PathBuf,
        cfg: Config,
        ui_tx: Sender<UiRequest>,
        app_tx: Sender<AppCommand>,
    ) -> Arc<Self> {
        let history_path = history::default_path(&config_path);
        let history = HistoryStore::load(&history_path);
        let models = discover_models(&config_path, &cfg);
        Arc::new(Self {
            config_path,
            history_path,
            phase: Mutex::new(Phase::Idle),
            level: Arc::new(AtomicU32::new(0)),
            history: Mutex::new(history),
            config: Mutex::new(cfg),
            config_rev: AtomicU64::new(1),
            models: Mutex::new(models),
            notice: Mutex::new(None),
            notice_seq: AtomicU64::new(0),
            ui_ctx: Mutex::new(None),
            ui_tx,
            app_tx,
            tray_tid: AtomicU32::new(0),
            tray_tip: Mutex::new(String::new()),
            tray_status: AtomicU32::new(0),
            tray_wake: Mutex::new(None),
            overlay_tx: Mutex::new(None),
            partial_text: Mutex::new(String::new()),
            picker_target_hwnd: Mutex::new(0),
            live_streaming: Arc::new(AtomicBool::new(false)),
            cancel_session: Arc::new(AtomicU64::new(0)),
        })
    }

    pub fn is_live_streaming(&self) -> bool {
        self.live_streaming.load(Ordering::Acquire)
    }

    pub fn show_paste_last(&self, target_hwnd: isize) {
        *lock(&self.picker_target_hwnd) = target_hwnd;
        if let Some(ctx) = lock(&self.ui_ctx).as_ref() {
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
            ctx.request_repaint();
        } else {
            let _ = self.ui_tx.send(UiRequest::OpenPasteLast(target_hwnd));
        }
    }

    /// Opens the dashboard, or raises it when it is already open (queuing another open would
    /// make the window pop up again right after closing).
    pub fn show_ui(&self) {
        if let Some(ctx) = lock(&self.ui_ctx).as_ref() {
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
            ctx.request_repaint();
        } else {
            let _ = self.ui_tx.send(UiRequest::Open);
        }
    }

    /// True when the dashboard is open and one of its text fields has keyboard focus,
    /// so dictation should be typed into that field rather than skipped.
    pub fn ui_text_focused(&self) -> bool {
        let ctx = lock(&self.ui_ctx).clone();
        ctx.map(|c| c.memory(|m| m.focused().is_some()))
            .unwrap_or(false)
    }

    pub fn set_overlay_wake(&self, tx: Sender<()>) {
        *lock(&self.overlay_tx) = Some(tx);
    }

    pub fn set_partial_text(&self, text: &str) {
        *lock(&self.partial_text) = text.to_string();
        self.notify();
    }

    pub fn notify(&self) {
        if let Some(ctx) = lock(&self.ui_ctx).as_ref() {
            ctx.request_repaint();
        }
        if let Some(tx) = lock(&self.overlay_tx).as_ref() {
            let _ = tx.try_send(());
        }
    }

    pub fn set_phase(&self, phase: Phase) {
        *lock(&self.phase) = phase;
        self.notify();
    }

    /// Queues a toast for the dashboard (ignored while the UI is closed).
    pub fn notice(&self, kind: NoticeKind, text: impl Into<String>) {
        let seq = self.notice_seq.fetch_add(1, Ordering::Relaxed) + 1;
        *lock(&self.notice) = Some(Notice {
            seq,
            text: text.into(),
            kind,
        });
        self.notify();
    }

    /// Rebuilds the model list from disk + the current config.
    pub fn refresh_models(&self) {
        let cfg = lock(&self.config).clone();
        let list = discover_models(&self.config_path, &cfg);
        *lock(&self.models) = list;
        self.notify();
    }

    pub fn set_config(&self, cfg: Config) {
        *lock(&self.config) = cfg;
        self.config_rev.fetch_add(1, Ordering::Release);
        self.refresh_models();
    }

    pub fn current_model(&self) -> Option<ModelInfo> {
        let cfg = lock(&self.config).clone();
        let current = cfg.model_path(&self.config_path);
        lock(&self.models)
            .iter()
            .find(|m| same_path(&m.path, &current) || m.config_path == cfg.model.path)
            .cloned()
    }

    /// Updates the tray tooltip and icon badge through the tray thread
    /// (the tray icon itself is not `Send`).
    pub fn set_tray_status(&self, tip: &str, status: u32) {
        *lock(&self.tray_tip) = tip.to_string();
        self.tray_status.store(status, Ordering::Release);
        #[cfg(windows)]
        {
            let tid = self.tray_tid.load(Ordering::Acquire);
            if tid != 0 {
                // SAFETY: PostThreadMessageW only posts to the tray thread's message queue.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                        tid,
                        crate::tray::WM_GRIM_UPDATE,
                        0,
                        0,
                    );
                }
            }
        }
        #[cfg(not(windows))]
        if let Some(tx) = lock(&self.tray_wake).as_ref() {
            let _ = tx.try_send(());
        }
    }
}

/// Footer / tray friendly name for a configured trigger string.
pub fn trigger_short(trigger: &str) -> String {
    let t = trigger.trim().to_ascii_lowercase();
    if t == "copilot" {
        return "Copilot key".into();
    }
    match crate::hotkey::Trigger::parse(trigger) {
        Ok(tr) => tr.keycaps().join(" + "),
        Err(_) => trigger.to_string(),
    }
}

pub fn mode_label(mode: crate::config::ActivationMode) -> &'static str {
    match mode {
        crate::config::ActivationMode::PushToTalk => "push to talk",
        crate::config::ActivationMode::Toggle => "toggle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_models_includes_gguf_and_bin_and_skips_vad() {
        let dir = std::env::temp_dir().join(format!("grim-state-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let models_dir = dir.join("models");
        std::fs::create_dir_all(&models_dir).unwrap();
        std::fs::write(models_dir.join("parakeet-unified-en-0.6b-Q8_0.gguf"), b"x").unwrap();
        std::fs::write(models_dir.join("ggml-small-q5_1.bin"), b"y").unwrap();
        std::fs::write(models_dir.join("silero-vad-v5.gguf"), b"z").unwrap();
        std::fs::write(models_dir.join("notes.txt"), b"n").unwrap();

        let cfg_path = dir.join("grim.toml");
        let cfg = Config::default();
        let found = discover_models(&cfg_path, &cfg);
        let names: Vec<&str> = found.iter().map(|m| m.display.as_str()).collect();
        assert!(names.contains(&"parakeet-unified-en-0.6b-Q8_0"));
        assert!(names.contains(&"small-q5_1"));
        assert!(!names.iter().any(|n| n.contains("silero-vad")));
        assert!(!names.iter().any(|n| n.contains("notes")));

        let (_, ram) = model_hints("Parakeet-Unified-En-0.6b-Q8_0");
        assert_eq!(ram, "~1.1 GB");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
