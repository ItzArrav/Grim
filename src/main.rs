//! grim - low-memory local dictation for Windows.
//!
//! Hold (or toggle) a hotkey, speak English or Hindi, and the transcript is pasted
//! into whatever app has focus. Local-only: audio never leaves the machine.
//!
//! Process layout:
//! - main thread: orchestrator loop (hotkey events, ASR results, tray/UI commands)
//! - hotkey-hook thread: WH_KEYBOARD_LL message pump
//! - asr-worker thread: owns the whisper model, below-normal priority
//! - tray thread: tray icon + Win32 message pump
//! - ui-manager thread: creates the egui dashboard only when asked, then goes back to sleep
//!
//! Release builds are compiled as a Windows GUI app (`windows_subsystem = "windows"`): no
//! console window, it just sits in the tray. Debug builds keep the console for logs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod asr;
mod audio;
mod autostart;
mod cloud;
mod config;
mod foreground;
mod history;
mod hotkey;
mod icon;
mod inject;
mod mcp;
mod notes;
mod overlay;
mod postprocess;
mod server;
mod state;
mod tray;
mod ui;

use anyhow::{Context, Result};
use crossbeam_channel as channel;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use config::{ActivationMode, Config};
use history::HistoryEntry;
use hotkey::{HotkeyEvent, Trigger};
use state::{lock, AppCommand, NoticeKind, Phase, Shared, UiRequest};

fn main() {
    attach_parent_console();
    if let Err(e) = run() {
        report_fatal(&format!("{e:#}"));
        std::process::exit(1);
    }
}

/// The release build is a GUI app, so it has no console of its own. When it is started from a
/// terminal (--help, --file, --sniff-keys, ...), attach to that console so output is visible;
/// when it is double-clicked, nothing is shown and it just runs in the tray.
fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        // Fails harmlessly when there is no parent console or we already have one.
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Without a console a startup failure would be invisible, so show a message box in tray/UI mode.
/// Non-tray CLI subcommands (--file, transcribe, status, mcp, ...) print to stderr instead.
fn report_fatal(msg: &str) {
    eprintln!("[grim] fatal: {msg}");
    let is_cli = std::env::args().skip(1).any(|a| {
        matches!(
            a.as_str(),
            "--file"
                | "-f"
                | "transcribe"
                | "mcp"
                | "status"
                | "toggle"
                | "dictation"
                | "meeting"
                | "cancel"
                | "history"
                | "notes"
                | "--list-devices"
                | "--sniff-keys"
                | "--test-mic"
                | "--export-icon"
                | "--help"
                | "-h"
        )
    });
    if is_cli {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        // SAFETY: plain Win32 calls; strings are NUL-terminated and outlive the call.
        let has_console = unsafe { !GetConsoleWindow().is_null() };
        if !has_console {
            let title = wide("Grim");
            let text = wide(&format!("Grim could not start:\n\n{msg}"));
            unsafe {
                MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
            }
        }
    }
}

fn run() -> Result<()> {
    // Be per-monitor DPI aware from the start so window sizes computed in points match the
    // real display (winit would set the same context later, but we need it before that).
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let cli = parse_args()?;
    // Absolute so the dashboard, history file and wav folder all agree on one location
    // regardless of the working directory the app was started from.
    let config_path = std::path::absolute(&cli.config).unwrap_or_else(|_| cli.config.clone());
    let cfg = Config::load(&config_path)?;
    if cfg.autostart {
        if let Err(e) = autostart::sync(true, &config_path) {
            eprintln!("[grim] autostart sync failed: {e:#}");
        }
    }
    if cli.mcp {
        return mcp::run_stdio(&config_path);
    }
    if let Some(cmd) = cli.control {
        let api_port = cli
            .serve_port
            .unwrap_or_else(|| if cfg.server.port > 0 { cfg.server.port } else { 7865 });
        return run_cli_control(cmd, api_port, &config_path);
    }
    let model_path = cfg.model_path(&config_path);

    if cli.list_devices {
        println!("input devices:");
        for (i, name) in audio::list_input_devices()?.iter().enumerate() {
            println!("  [{i}] {name}");
        }
        return Ok(());
    }

    if let Some(wav) = &cli.file {
        return transcribe_file(&cfg, &model_path, wav);
    }

    if cli.test_mic {
        return test_mic(&cfg);
    }

    if let Some(path) = &cli.export_icon {
        icon::write_ico(path).with_context(|| format!("writing {}", path.display()))?;
        println!("wrote {}", path.display());
        return Ok(());
    }

    if cli.sniff_keys {
        let trigger = Trigger::parse(&cfg.hotkey.trigger).ok();
        match &trigger {
            Some(t) => println!(
                "grim --sniff-keys \u{2014} watching raw keyboard input. Configured trigger: '{}' = {}",
                cfg.hotkey.trigger,
                t.describe()
            ),
            None => println!(
                "grim --sniff-keys \u{2014} watching raw keyboard input. (hotkey.trigger '{}' is not valid, showing keys only)",
                cfg.hotkey.trigger
            ),
        }
        println!("Press the Copilot key once, then also try Win+C. Keys nothing is swallowing; Ctrl+C quits.\n");
        let handle = hotkey::spawn_sniffer(trigger).context("installing keyboard sniffer")?;
        let _ = handle.join();
        return Ok(());
    }

    let trigger = Trigger::parse(&cfg.hotkey.trigger).with_context(|| {
        format!(
            "invalid hotkey.trigger '{}' in {}",
            cfg.hotkey.trigger,
            config_path.display()
        )
    })?;

    // Single instance: a second `grim` (or double-click) opens the running instance's dashboard.
    #[allow(unused_mut)]
    let mut primary = match try_become_primary() {
        Some(handles) => handles,
        None => {
            signal_existing_show();
            println!("Grim is already running \u{2014} opening its dashboard.");
            return Ok(());
        }
    };

    let (app_tx, app_rx) = channel::unbounded::<AppCommand>();
    let (ui_tx, ui_rx) = channel::unbounded::<UiRequest>();
    let shared = Shared::new(config_path.clone(), cfg.clone(), ui_tx.clone(), app_tx.clone());

    // Dashboard window manager (sleeps until UiRequest::Open).
    ui::spawn_manager(shared.clone(), ui_rx);

    // System tray icon (menu: Open Grim - Start / stop dictation - Quit).
    if let Err(e) = tray::spawn(shared.clone()) {
        eprintln!("[grim] tray icon unavailable: {e:#}");
    }

    // Second-instance "show dashboard" signal (named Win32 event on Windows, Unix socket on Linux).
    #[cfg(windows)]
    if !primary.event.is_null() {
        let h = primary.event as usize;
        let tx = app_tx.clone();
        let _ = std::thread::Builder::new()
            .name("show-event".into())
            .spawn(move || unsafe {
                let ev = h as windows_sys::Win32::Foundation::HANDLE;
                loop {
                    if windows_sys::Win32::System::Threading::WaitForSingleObject(
                        ev,
                        windows_sys::Win32::System::Threading::INFINITE,
                    ) != 0
                    {
                        break;
                    }
                    if tx.send(AppCommand::OpenUi).is_err() {
                        break;
                    }
                }
            });
    }
    #[cfg(unix)]
    if let Some(listener) = primary.listener.take() {
        let tx = app_tx.clone();
        let _ = std::thread::Builder::new()
            .name("show-event".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    drop(stream);
                    if tx.send(AppCommand::OpenUi).is_err() {
                        break;
                    }
                }
            });
    }

    let mode_label = match cfg.hotkey.mode {
        ActivationMode::PushToTalk => "push-to-talk (hold)",
        ActivationMode::Toggle => "toggle (press to start / stop)",
    };
    println!("grim \u{2014} local dictation (English + Hindi)");
    println!("  trigger : {} \u{2014} {}", trigger.describe(), mode_label);
    println!("  model   : {}", model_path.display());
    println!(
        "  engine  : {}",
        match cfg.model.engine {
            config::Engine::Local => "local (transcribe.cpp)".to_string(),
            config::Engine::FastLocal if !cfg.model.fast_cmd.trim().is_empty() => {
                format!("fast local ({})", cfg.model.fast_cmd.trim())
            }
            config::Engine::FastLocal => "fast local (greedy whisper)".to_string(),
            config::Engine::Cloud => format!("cloud ({})", cfg.cloud.model),
        }
    );
    println!("  language: {}", cfg.model.language);
    println!("  output  : {:?}", cfg.output.method);
    if !model_path.exists() {
        println!("  ! model file not found \u{2014} run scripts/fetch-model.ps1 or set [model] path in the config");
    }
    println!("  tray icon is active; --ui opens the dashboard, Ctrl+C quits");
    println!();

    // 1) Global hotkey hook thread + floating bottom overlay thread + optional local HTTP API.
    let overlay_tx = overlay::spawn(shared.clone());
    shared.set_overlay_wake(overlay_tx);
    let (hk_tx, hk_rx) = channel::unbounded::<HotkeyEvent>();
    hotkey::spawn(trigger, hk_tx).context("installing keyboard hook")?;
    let paste_trigger = if cfg.hotkey.paste_last.trim().is_empty() {
        None
    } else {
        Trigger::parse(&cfg.hotkey.paste_last).ok()
    };
    hotkey::set_paste_last(paste_trigger);
    let api_port = cli.serve_port.unwrap_or(cfg.server.port);
    if api_port > 0 {
        server::spawn(api_port, shared.clone(), app_tx.clone());
    }

    // 2) ASR worker thread (owns the model). Jobs are bounded so rapid clips can't grow memory;
    //    config updates go through a separate unbounded channel and apply between clips.
    let (job_tx, job_rx) = channel::bounded::<asr::AsrMsg>(128);
    let (worker_cfg_tx, worker_cfg_rx) = channel::unbounded::<asr::WorkerConfig>();
    let (res_tx, res_rx) = channel::unbounded::<asr::WorkerResult>();
    let initial_worker_cfg = worker_config(&cfg, &model_path);
    asr::spawn_worker(
        initial_worker_cfg,
        Some(shared.live_streaming.clone()),
        Some(shared.cancel_session.clone()),
        job_rx,
        worker_cfg_rx,
        res_tx,
    );

    let mut core = Core {
        shared: shared.clone(),
        cfg,
        config_path: config_path.clone(),
        job_tx,
        worker_cfg_tx,
        next_session_id: 1,
        active: None,
        sessions: HashMap::new(),
        meeting: None,
        scheduled_sends: Vec::new(),
        last_call_notice: String::new(),
        last_call_platform: None,
    };
    core.refresh_phase();

    if cli.ui {
        shared.show_ui();
    }

    loop {
        let mut tick = if core.should_poll_live_stream() {
            Duration::from_millis(LIVE_POLL_MS)
        } else if core.should_poll_chunks() {
            Duration::from_millis(150)
        } else {
            Duration::from_secs(3)
        };
        if let Some(d) = core.next_send_delay() {
            tick = tick.min(d).min(Duration::from_secs(1));
        }
        channel::select! {
            recv(hk_rx) -> msg => {
                let Ok(ev) = msg else { break };
                core.on_hotkey(ev);
            }
            recv(res_rx) -> msg => {
                let Ok(res) = msg else { break };
                core.on_result(res);
            }
            recv(app_rx) -> msg => {
                let Ok(cmd) = msg else { break };
                match cmd {
                    AppCommand::OpenUi => shared.show_ui(),
                    AppCommand::Toggle => core.toggle(),
                    AppCommand::ToggleMeeting => core.toggle_meeting(),
                    AppCommand::Hotkey(ev) => core.on_hotkey(ev),
                    AppCommand::PasteInto(target_hwnd, text) => core.paste_into(target_hwnd, &text),
                    AppCommand::Cancel => core.cancel(),
                    AppCommand::SaveConfig(new_cfg) => core.apply_config(*new_cfg),
                    AppCommand::Quit => {
                        println!("[grim] quitting");
                        break;
                    }
                }
            }
            recv(channel::after(tick)) -> _ => {
                core.poll_chunk();
                core.flush_due_sends();
                core.check_meeting_presence();
            }
        }
    }

    // Keep the singleton mutex handle alive until the loop exits.
    drop(primary);
    Ok(())
}

// --------------------------- orchestrator state ---------------------------

const CHUNK_MIN_SECS: f32 = 8.0;
const CHUNK_MAX_SECS: f32 = 14.0;
const CHUNK_PAUSE_MS: u32 = 320;
const LIVE_POLL_MS: u64 = 60;
const MIN_STREAM_CHUNK_MS: usize = 80;

struct ActiveSession {
    id: u64,
    recorder: audio::Recording,
    started_at: Instant,
    next_seq: usize,
    app: String,
    hwnd: isize,
    site: Option<&'static str>,
    meeting_platform: Option<&'static str>,
    prompt_override: Option<String>,
    model: String,
    total_audio_ms: u64,
    max_rms: f32,
    pending_pcm: Vec<f32>,
    wav_chunks: Vec<Vec<f32>>,
    is_meeting: bool,
    live_streaming: bool,
    stream_failed: bool,
}

struct ActiveMeeting {
    id: u64,
    note: notes::MeetingNote,
    model: String,
    total_audio_ms: u64,
    total_asr_ms: u64,
    final_seq: Option<usize>,
    received: usize,
}

struct PendingSession {
    app: String,
    hwnd: isize,
    site: Option<&'static str>,
    meeting_platform: Option<&'static str>,
    model: String,
    total_audio_ms: u64,
    stop_at: Option<Instant>,
    final_seq: Option<usize>,
    chunks: Vec<Option<asr::Transcript>>,
    cancelled: bool,
}

impl PendingSession {
    fn is_ready(&self) -> bool {
        let Some(n) = self.final_seq else {
            return false;
        };
        self.chunks.len() > n && self.chunks[..=n].iter().all(|c| c.is_some())
    }
}

struct ScheduledSend {
    due: Instant,
    hwnd: isize,
    app: String,
}

struct Core {
    shared: Arc<Shared>,
    cfg: Config,
    config_path: PathBuf,
    job_tx: channel::Sender<asr::AsrMsg>,
    worker_cfg_tx: channel::Sender<asr::WorkerConfig>,
    next_session_id: u64,
    active: Option<ActiveSession>,
    sessions: HashMap<u64, PendingSession>,
    meeting: Option<ActiveMeeting>,
    scheduled_sends: Vec<ScheduledSend>,
    last_call_notice: String,
    last_call_platform: Option<(&'static str, Instant)>,
}

fn combined_initial_prompt(text: &config::TextConfig, _language: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let base = text.initial_prompt.trim();
    if !base.is_empty() {
        parts.push(base.to_string());
    }
    if text.hinglish_latin {
        parts.push(
            "Transcribe Hindi words in Latin script (Roman script), e.g. 'mujhe kal office jana hai'."
                .to_string(),
        );
    }
    let dict: Vec<&str> = text
        .dictionary
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if !dict.is_empty() {
        parts.push(format!("Terms: {}.", dict.join(", ")));
    }
    parts.join(" ")
}

fn worker_config(cfg: &Config, model_path: &Path) -> asr::WorkerConfig {
    asr::WorkerConfig {
        engine: cfg.model.engine,
        cloud: cfg.cloud.clone(),
        model_path: model_path.to_path_buf(),
        threads: cfg.model.threads,
        language: cfg.model.language.clone(),
        initial_prompt: combined_initial_prompt(&cfg.text, &cfg.model.language),
        dictionary: cfg.text.dictionary.clone(),
        replacements: cfg.text.replacements.clone(),
        flash_attn: cfg.model.flash_attn,
        use_gpu: cfg.model.use_gpu,
        beam_size: cfg.model.beam_size,
        unload_after_minutes: cfg.model.unload_after_minutes,
        fast_cmd: cfg.model.fast_cmd.clone(),
    }
}

impl Core {
    fn should_poll_live_stream(&self) -> bool {
        self.active
            .as_ref()
            .map(|a| !a.is_meeting && a.live_streaming && !a.stream_failed)
            .unwrap_or(false)
    }

    fn cancel_live_stream(&self, session_id: u64) {
        self.shared
            .cancel_session
            .store(session_id, Ordering::Release);
        let _ = self
            .job_tx
            .try_send(asr::AsrMsg::StreamCancel { session_id });
    }

    fn record_pending_finish(
        &mut self,
        id: u64,
        app: String,
        hwnd: isize,
        site: Option<&'static str>,
        meeting_platform: Option<&'static str>,
        model: &str,
        total_audio_ms: u64,
        final_seq: usize,
    ) {
        let pend = self.ensure_pending_session(id, &app, hwnd, site, meeting_platform, model);
        pend.app = app;
        pend.hwnd = hwnd;
        pend.site = site;
        pend.meeting_platform = meeting_platform;
        pend.total_audio_ms = total_audio_ms;
        pend.stop_at = Some(Instant::now());
        pend.final_seq = Some(final_seq);
    }

    fn should_poll_chunks(&self) -> bool {
        self.active
            .as_ref()
            .map(|a| a.is_meeting || self.cfg.model.engine != config::Engine::Cloud)
            .unwrap_or(false)
    }

    fn refresh_phase(&self) {
        let queued = self
            .sessions
            .values()
            .filter(|s| !s.cancelled && s.stop_at.is_some())
            .count()
            + usize::from(self.meeting.as_ref().map(|m| m.final_seq.is_some()).unwrap_or(false));
        let phase = if let Some(act) = &self.active {
            if act.is_meeting {
                let words = self.meeting.as_ref().map(|m| m.note.words).unwrap_or(0);
                Phase::Meeting {
                    started: act.started_at,
                    words,
                }
            } else {
                Phase::Recording {
                    started: act.started_at,
                }
            }
        } else if queued > 0 {
            Phase::Transcribing { queued }
        } else {
            Phase::Idle
        };
        let (tip, status) = match &phase {
            Phase::Idle => {
                if let Some(d) = self.next_send_delay() {
                    let secs = d.as_secs().max(1);
                    (format!("Grim - sending in {secs}s..."), 2)
                } else {
                    ("Grim - ready".to_string(), 0)
                }
            }
            Phase::Recording { .. } => ("Grim - listening (mic on)...".to_string(), 1),
            Phase::Meeting { .. } => ("Grim - recording meeting notes...".to_string(), 1),
            Phase::Transcribing { .. } => ("Grim - transcribing...".to_string(), 2),
        };
        self.shared.set_phase(phase);
        self.shared.set_tray_status(&tip, status);
    }

    fn on_hotkey(&mut self, ev: HotkeyEvent) {
        if ev == HotkeyEvent::PasteLast {
            let hwnd = if foreground::foreground_is_self() {
                0
            } else {
                foreground::foreground_hwnd()
            };
            self.shared.show_paste_last(hwnd);
            return;
        }
        match (self.cfg.hotkey.mode, ev) {
            // Push-to-talk: hold to record, release to transcribe.
            (ActivationMode::PushToTalk, HotkeyEvent::Pressed) => self.start_recording(),
            (ActivationMode::PushToTalk, HotkeyEvent::Released) => self.stop_recording(),
            // Toggle: first press starts, second press stops.
            (ActivationMode::Toggle, HotkeyEvent::Pressed) => self.toggle(),
            (ActivationMode::Toggle, HotkeyEvent::Released) => {}
            (_, HotkeyEvent::PasteLast) => {}
        }
    }

    fn paste_into(&mut self, target_hwnd: isize, text: &str) {
        if text.is_empty() {
            return;
        }
        if target_hwnd != 0 {
            foreground::focus_hwnd(target_hwnd);
            std::thread::sleep(Duration::from_millis(70));
        }
        match inject::deliver(
            text,
            self.cfg.output.method,
            self.cfg.output.restore_clipboard,
        ) {
            Ok(()) => {
                let words = text.split_whitespace().count();
                self.shared.notice(
                    NoticeKind::Success,
                    format!(
                        "Pasted from history - {words} {}",
                        if words == 1 { "word" } else { "words" }
                    ),
                );
            }
            Err(e) => {
                self.shared
                    .notice(NoticeKind::Error, format!("Couldn't paste history entry: {e:#}"));
            }
        }
    }

    fn next_send_delay(&self) -> Option<Duration> {
        let now = Instant::now();
        self.scheduled_sends
            .iter()
            .map(|s| s.due.saturating_duration_since(now))
            .min()
    }

    fn flush_due_sends(&mut self) {
        if self.scheduled_sends.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut ready = Vec::new();
        let mut rest = Vec::new();
        for s in self.scheduled_sends.drain(..) {
            if s.due <= now {
                ready.push(s);
            } else {
                rest.push(s);
            }
        }
        let had_pending = !ready.is_empty() || !rest.is_empty();
        self.scheduled_sends = rest;
        for s in ready {
            if foreground::is_foreground_hwnd(s.hwnd) {
                match inject::press_enter() {
                    Ok(()) => {
                        println!("\u{bb} [enter in {}]", s.app);
                        self.shared
                            .notice(NoticeKind::Success, format!("Sent (Enter) in {}", s.app));
                    }
                    Err(e) => {
                        eprintln!("  ! delayed send failed: {e:#}");
                        self.shared
                            .notice(NoticeKind::Error, format!("Couldn't press Enter: {e:#}"));
                    }
                }
            } else {
                eprintln!("[grim] delayed send skipped (switched away from {})", s.app);
                self.shared.notice(
                    NoticeKind::Info,
                    format!("Delayed send skipped (switched away from {})", s.app),
                );
            }
        }
        if had_pending {
            self.refresh_phase();
        }
    }

    fn start_recording(&mut self) {
        if self.active.is_some() {
            return;
        }
        match audio::start(&self.cfg.audio, self.shared.level.clone()) {
            Ok(recorder) => {
                let id = self.next_session_id;
                self.next_session_id += 1;
                let app = foreground::foreground_app();
                let hwnd = foreground::foreground_hwnd();
                let title = foreground::foreground_title();
                let site = if foreground::app_profile(&app) == foreground::AppProfile::Browser {
                    foreground::browser_site(&title)
                } else {
                    None
                };
                let meeting_platform = foreground::detect_meeting_platform(&app, &title);
                if let Some(p) = meeting_platform {
                    self.last_call_platform = Some((p, Instant::now()));
                }
                let config_dir = self
                    .config_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."));
                let terms = foreground::workspace_terms(
                    &title,
                    &app,
                    &self.cfg.text.workspace_dirs,
                    config_dir,
                );
                let prompt_override = if terms.is_empty() {
                    None
                } else {
                    let base = combined_initial_prompt(&self.cfg.text, &self.cfg.model.language);
                    let joined = terms.join(", ");
                    Some(if base.is_empty() {
                        format!("Project files and identifiers: {joined}.")
                    } else {
                        format!("{base} Project files: {joined}.")
                    })
                };
                let model_path = self.cfg.model_path(&self.config_path);
                let model = asr::model_display_name(&model_path);
                let wants_live = self.cfg.model.engine == config::Engine::Local
                    && self.shared.is_live_streaming();
                let live_streaming = wants_live
                    && self
                        .job_tx
                        .try_send(asr::AsrMsg::StreamBegin { session_id: id })
                        .is_ok();
                self.shared.set_partial_text("");
                self.active = Some(ActiveSession {
                    id,
                    recorder,
                    started_at: Instant::now(),
                    next_seq: 0,
                    app,
                    hwnd,
                    site,
                    meeting_platform,
                    prompt_override,
                    model,
                    total_audio_ms: 0,
                    max_rms: 0.0,
                    pending_pcm: Vec::new(),
                    wav_chunks: Vec::new(),
                    is_meeting: false,
                    live_streaming,
                    stream_failed: false,
                });
                overlay::play_cue(true, self.cfg.audio.sound_cue);
                self.refresh_phase();
            }
            Err(e) => {
                eprintln!("[grim] audio error: {e:#}");
                self.shared
                    .notice(NoticeKind::Error, format!("Microphone error: {e:#}"));
            }
        }
    }

    fn recent_call_platform(&self) -> Option<&'static str> {
        let app = foreground::foreground_app();
        let title = foreground::foreground_title();
        if let Some(p) = foreground::detect_meeting_platform(&app, &title) {
            return Some(p);
        }
        self.last_call_platform
            .filter(|(_, seen)| seen.elapsed() < Duration::from_secs(600))
            .map(|(p, _)| p)
    }

    fn check_meeting_presence(&mut self) {
        if self.active.is_some() || foreground::foreground_is_self() {
            return;
        }
        let app = foreground::foreground_app();
        let title = foreground::foreground_title();
        if let Some(plat) = foreground::detect_meeting_platform(&app, &title) {
            self.last_call_platform = Some((plat, Instant::now()));
            let key = format!("{plat}:{title}");
            if self.last_call_notice != key {
                self.last_call_notice = key;
                self.shared.notice(
                    NoticeKind::Info,
                    format!("{plat} detected - click Copilot and say 'meeting is on' to record"),
                );
            }
        }
    }

    fn start_meeting(&mut self, platform: Option<&'static str>) {
        if let Some(act) = &self.active {
            if act.is_meeting {
                self.shared
                    .notice(NoticeKind::Info, "Meeting notes are already recording");
            } else {
                self.shared
                    .notice(NoticeKind::Info, "Stop current dictation before starting meeting notes");
            }
            return;
        }
        if self.meeting.is_some() {
            self.shared
                .notice(NoticeKind::Info, "Still saving previous meeting note");
            return;
        }
        let plat = platform.or_else(|| self.recent_call_platform());
        let note = match notes::MeetingNote::create(&self.config_path, plat) {
            Ok(n) => n,
            Err(e) => {
                self.shared
                    .notice(NoticeKind::Error, format!("Couldn't create meeting note: {e:#}"));
                return;
            }
        };
        let mut audio_cfg = self.cfg.audio.clone();
        audio_cfg.max_seconds = audio_cfg.max_seconds.max(7200);
        match audio::start_with_loopback(&audio_cfg, self.shared.level.clone()) {
            Ok((recorder, loopback_on)) => {
                let id = self.next_session_id;
                self.next_session_id += 1;
                let model = asr::model_display_name(&self.cfg.model_path(&self.config_path));
                let rel = note.rel_display.clone();
                self.meeting = Some(ActiveMeeting {
                    id,
                    note,
                    model: model.clone(),
                    total_audio_ms: 0,
                    total_asr_ms: 0,
                    final_seq: None,
                    received: 0,
                });
                self.active = Some(ActiveSession {
                    id,
                    recorder,
                    started_at: Instant::now(),
                    next_seq: 0,
                    app: plat.unwrap_or("Meeting Notes").into(),
                    hwnd: 0,
                    site: None,
                    meeting_platform: plat,
                    prompt_override: None,
                    model,
                    total_audio_ms: 0,
                    max_rms: 0.0,
                    pending_pcm: Vec::new(),
                    wav_chunks: Vec::new(),
                    is_meeting: true,
                    live_streaming: false,
                    stream_failed: false,
                });
                let suffix = match (plat, loopback_on) {
                    (Some(p), true) => format!(" ({p} + system audio)"),
                    (Some(p), false) => format!(" ({p})"),
                    (None, true) => " (Mic + system audio)".to_string(),
                    (None, false) => String::new(),
                };
                println!("\u{2026} meeting notes started{suffix} -> {rel}");
                self.shared.notice(
                    NoticeKind::Success,
                    format!("Recording meeting{suffix} -> {rel} (tap Copilot or tray to stop)"),
                );
                overlay::play_cue(true, self.cfg.audio.sound_cue);
                self.refresh_phase();
            }
            Err(e) => {
                let _ = std::fs::remove_file(&note.path);
                self.shared
                    .notice(NoticeKind::Error, format!("Microphone error: {e:#}"));
            }
        }
    }

    fn toggle_meeting(&mut self) {
        if self.active.as_ref().map(|a| a.is_meeting).unwrap_or(false) {
            self.stop_meeting();
        } else {
            self.start_meeting(None);
        }
    }

    fn stop_meeting(&mut self) {
        let Some(mut act) = self.active.take() else {
            return;
        };
        let min_rms = if self.cfg.audio.whisper_mode { 0.00018 } else { 0.0008 };
        let (mut mic_16k, lb_opt) = act.recorder.stop_tracks();
        overlay::play_cue(false, self.cfg.audio.sound_cue);
        if self.cfg.audio.denoise && !mic_16k.is_empty() {
            audio::denoise_16k(&mut mic_16k);
        }
        let has_lb = lb_opt.is_some();
        let mic_active =
            mic_16k.len() >= (audio::TARGET_RATE as usize / 3) && audio::rms(&mic_16k) >= min_rms;
        if self.cfg.audio.whisper_mode && mic_active {
            audio::boost_quiet_audio(&mut mic_16k);
        }

        let mut sent_any = false;
        let mut last_seq = act.next_seq;
        let mut tail_ms = 0u64;

        if mic_active {
            let seq = act.next_seq;
            act.next_seq += 1;
            last_seq = seq;
            tail_ms += (mic_16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
            if self
                .job_tx
                .try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                    session_id: act.id,
                    seq,
                    audio_16k: mic_16k,
                    speaker: if has_lb { Some("You") } else { None },
                    prompt_override: None,
                }))
                .is_ok()
            {
                sent_any = true;
            }
        }

        if let Some(mut lb_16k) = lb_opt {
            if self.cfg.audio.denoise && !lb_16k.is_empty() {
                audio::denoise_16k(&mut lb_16k);
            }
            let lb_active =
                lb_16k.len() >= (audio::TARGET_RATE as usize / 3) && audio::rms(&lb_16k) >= min_rms;
            if lb_active {
                if self.cfg.audio.whisper_mode {
                    audio::boost_quiet_audio(&mut lb_16k);
                }
                let seq = act.next_seq;
                act.next_seq += 1;
                last_seq = seq;
                tail_ms += (lb_16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
                if self
                    .job_tx
                    .try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                        session_id: act.id,
                        seq,
                        audio_16k: lb_16k,
                        speaker: Some("Remote"),
                        prompt_override: None,
                    }))
                    .is_ok()
                {
                    sent_any = true;
                }
            }
        }

        if !sent_any {
            let seq = act.next_seq;
            last_seq = seq;
            if self
                .job_tx
                .try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                    session_id: act.id,
                    seq,
                    audio_16k: Vec::new(),
                    speaker: None,
                    prompt_override: None,
                }))
                .is_err()
            {
                if let Some(m) = self.meeting.take() {
                    let _ = m.note.finish();
                }
                self.refresh_phase();
                return;
            }
        }

        if let Some(m) = self.meeting.as_mut() {
            m.total_audio_ms += tail_ms;
            m.final_seq = Some(last_seq);
        }
        self.refresh_phase();
    }

    fn ensure_pending_session(
        &mut self,
        id: u64,
        app: &str,
        hwnd: isize,
        site: Option<&'static str>,
        meeting_platform: Option<&'static str>,
        model: &str,
    ) -> &mut PendingSession {
        self.sessions.entry(id).or_insert_with(|| PendingSession {
            app: app.to_string(),
            hwnd,
            site,
            meeting_platform,
            model: model.to_string(),
            total_audio_ms: 0,
            stop_at: None,
            final_seq: None,
            chunks: Vec::new(),
            cancelled: false,
        })
    }

    fn poll_chunk(&mut self) {
        if !self.should_poll_chunks() {
            return;
        }
        let Some(act) = self.active.as_mut() else {
            return;
        };
        let min_rms = if self.cfg.audio.whisper_mode { 0.00018 } else { 0.0008 };
        if act.is_meeting {
            let Some((mut mic_16k, lb_opt)) = act
                .recorder
                .drain_tracks_if_ready(CHUNK_MIN_SECS, CHUNK_MAX_SECS, CHUNK_PAUSE_MS)
            else {
                return;
            };
            if self.cfg.audio.denoise && !mic_16k.is_empty() {
                audio::denoise_16k(&mut mic_16k);
            }
            let has_lb = lb_opt.is_some();
            let mic_active = audio::rms(&mic_16k) >= min_rms;
            if mic_active {
                if self.cfg.audio.whisper_mode {
                    audio::boost_quiet_audio(&mut mic_16k);
                }
                let audio_ms = (mic_16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
                let seq = act.next_seq;
                if self
                    .job_tx
                    .try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                        session_id: act.id,
                        seq,
                        audio_16k: mic_16k,
                        speaker: if has_lb { Some("You") } else { None },
                        prompt_override: None,
                    }))
                    .is_ok()
                {
                    act.next_seq += 1;
                    act.total_audio_ms += audio_ms;
                    if let Some(m) = self.meeting.as_mut() {
                        m.total_audio_ms = act.total_audio_ms;
                    }
                }
            }
            if let Some(mut lb_16k) = lb_opt {
                if self.cfg.audio.denoise && !lb_16k.is_empty() {
                    audio::denoise_16k(&mut lb_16k);
                }
                let lb_active = lb_16k.len() >= (audio::TARGET_RATE as usize / 3)
                    && audio::rms(&lb_16k) >= min_rms;
                if lb_active {
                    if self.cfg.audio.whisper_mode {
                        audio::boost_quiet_audio(&mut lb_16k);
                    }
                    let audio_ms = (lb_16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
                    let seq = act.next_seq;
                    if self
                        .job_tx
                        .try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                            session_id: act.id,
                            seq,
                            audio_16k: lb_16k,
                            speaker: Some("Remote"),
                            prompt_override: None,
                        }))
                        .is_ok()
                    {
                        act.next_seq += 1;
                        act.total_audio_ms += audio_ms;
                        if let Some(m) = self.meeting.as_mut() {
                            m.total_audio_ms = act.total_audio_ms;
                        }
                    }
                }
            }
            return;
        }
        if act.live_streaming {
            if let Some(audio16k) = act.recorder.drain_incremental_16k(MIN_STREAM_CHUNK_MS) {
                act.max_rms = act.max_rms.max(audio::rms(&audio16k));
                if !self.cfg.audio.wav_dir.trim().is_empty() {
                    act.wav_chunks.push(audio16k.clone());
                }
                let audio_ms = (audio16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
                act.total_audio_ms += audio_ms;
                act.pending_pcm.extend_from_slice(&audio16k);
            }
            if !act.pending_pcm.is_empty() {
                let batch = std::mem::take(&mut act.pending_pcm);
                match self.job_tx.try_send(asr::AsrMsg::StreamChunk {
                    session_id: act.id,
                    audio_16k: batch,
                }) {
                    Ok(()) => {}
                    Err(channel::TrySendError::Full(asr::AsrMsg::StreamChunk {
                        audio_16k,
                        ..
                    })) => {
                        act.pending_pcm = audio_16k;
                    }
                    Err(channel::TrySendError::Full(_)) => {}
                    Err(channel::TrySendError::Disconnected(_)) => {
                        act.stream_failed = true;
                        eprintln!("[grim] asr worker disconnected during live stream");
                    }
                }
            }
            return;
        }
        let Some((mono, rate)) = act
            .recorder
            .drain_chunk_if_ready(CHUNK_MIN_SECS, CHUNK_MAX_SECS, CHUNK_PAUSE_MS)
        else {
            return;
        };
        let mut audio16k = audio::resample_to_16k(&mono, rate);
        if self.cfg.audio.denoise && !audio16k.is_empty() {
            audio::denoise_16k(&mut audio16k);
        }
        let save_wav = !self.cfg.audio.wav_dir.trim().is_empty();
        if save_wav {
            act.wav_chunks.push(audio16k.clone());
        }
        if audio::rms(&audio16k) < min_rms {
            return;
        }
        if self.cfg.audio.whisper_mode {
            audio::boost_quiet_audio(&mut audio16k);
        }
        let audio_ms = (audio16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
        let id = act.id;
        let seq = act.next_seq;
        let app = act.app.clone();
        let hwnd = act.hwnd;
        let site = act.site;
        let meeting_platform = act.meeting_platform;
        let prompt_override = act.prompt_override.clone();
        let model = act.model.clone();
        let secs = audio16k.len() as f32 / audio::TARGET_RATE as f32;
        println!("\u{2026} streaming chunk #{} ({secs:.1}s)", seq + 1);
        match self.job_tx.try_send(asr::AsrMsg::OneShot(asr::AsrJob {
            session_id: id,
            seq,
            audio_16k: audio16k,
            speaker: None,
            prompt_override,
        })) {
            Ok(()) => {
                act.next_seq += 1;
                act.total_audio_ms += audio_ms;
                let total_audio_ms = act.total_audio_ms;
                let pend =
                    self.ensure_pending_session(id, &app, hwnd, site, meeting_platform, &model);
                pend.total_audio_ms = total_audio_ms;
            }
            Err(channel::TrySendError::Full(_)) => {
                eprintln!("[grim] transcription backlog full - chunk dropped");
            }
            Err(channel::TrySendError::Disconnected(_)) => {
                eprintln!("[grim] asr worker is gone");
            }
        }
    }

    fn stop_recording(&mut self) {
        if self.active.as_ref().map(|a| a.is_meeting).unwrap_or(false) {
            self.stop_meeting();
            return;
        }
        let Some(mut act) = self.active.take() else {
            return;
        };
        let captured_secs = act.recorder.total_secs();
        let (mono, rate) = act.recorder.stop();
        overlay::play_cue(false, self.cfg.audio.sound_cue);
        let elapsed_secs = act.started_at.elapsed().as_secs_f32();
        let recorded_for = elapsed_secs.max(captured_secs);

        if act.stream_failed {
            self.shared.set_partial_text("");
            self.refresh_phase();
            return;
        }

        if act.next_seq == 0
            && (recorded_for < 0.35
                || (!act.live_streaming && mono.len() < (rate as usize / 3)))
        {
            if act.live_streaming {
                self.cancel_live_stream(act.id);
            }
            self.shared.set_partial_text("");
            eprintln!("[grim] clip too short ({recorded_for:.2}s) \u{2014} ignored");
            self.shared
                .notice(NoticeKind::Info, "Too short \u{2014} hold the key while you speak");
            self.refresh_phase();
            return;
        }

        let mut audio16k = audio::resample_to_16k(&mono, rate);
        if !act.live_streaming && self.cfg.audio.denoise && !audio16k.is_empty() {
            audio::denoise_16k(&mut audio16k);
        }
        let min_rms = if self.cfg.audio.whisper_mode { 0.00018 } else { 0.0008 };
        let tail_rms = audio::rms(&audio16k);
        let tail_silent = audio16k.len() < (audio::TARGET_RATE as usize / 3) || tail_rms < min_rms;
        if !act.live_streaming && !tail_silent {
            audio16k = audio::trim_silence_16k(&audio16k, min_rms);
            if self.cfg.audio.whisper_mode {
                audio::boost_quiet_audio(&mut audio16k);
            }
        }

        let clip_silent = if act.live_streaming {
            act.max_rms.max(tail_rms) < min_rms
        } else {
            act.next_seq == 0 && tail_silent
        };
        if clip_silent {
            if act.live_streaming {
                self.cancel_live_stream(act.id);
            }
            self.shared.set_partial_text("");
            let level = act.max_rms.max(tail_rms);
            eprintln!("[grim] clip is silent (rms {level:.5}) - ignored");
            let dev = if self.cfg.audio.device.trim().is_empty() {
                audio::default_input_device_name().unwrap_or_else(|| "default microphone".into())
            } else {
                self.cfg.audio.device.clone()
            };
            let short: String = if dev.chars().count() > 36 {
                format!("{}...", dev.chars().take(33).collect::<String>())
            } else {
                dev
            };
            self.shared.notice(
                NoticeKind::Info,
                format!("Didn't hear anything from {short} - try --test-mic"),
            );
            self.refresh_phase();
            return;
        }

        // Optional WAV dump for building a test corpus / benchmarking.
        // Relative folders are resolved next to grim.toml, like the model path.
        if !self.cfg.audio.wav_dir.trim().is_empty() {
            let mut dir = PathBuf::from(self.cfg.audio.wav_dir.trim());
            if dir.is_relative() {
                if let Some(parent) = self.config_path.parent() {
                    dir = parent.join(dir);
                }
            }
            let full_wav = if act.wav_chunks.is_empty() {
                audio16k.clone()
            } else {
                let total_len: usize =
                    act.wav_chunks.iter().map(|c| c.len()).sum::<usize>() + audio16k.len();
                let mut combined = Vec::with_capacity(total_len);
                for c in &act.wav_chunks {
                    combined.extend_from_slice(c);
                }
                combined.extend_from_slice(&audio16k);
                combined
            };
            if let Err(e) = dump_wav(&full_wav, &dir) {
                eprintln!("[grim] wav dump failed: {e:#}");
            }
        }

        let mut pending_pcm = std::mem::take(&mut act.pending_pcm);
        let tail_audio = if !act.live_streaming && act.next_seq > 0 && tail_silent {
            Vec::new()
        } else {
            audio16k
        };
        let tail_ms = (tail_audio.len() as u64 * 1000) / audio::TARGET_RATE as u64;
        let job_audio = if act.live_streaming && !pending_pcm.is_empty() {
            pending_pcm.extend_from_slice(&tail_audio);
            pending_pcm
        } else {
            tail_audio
        };
        let seq = act.next_seq;
        let secs = job_audio.len() as f32 / audio::TARGET_RATE as f32;
        if act.live_streaming {
            let total_secs = (act.total_audio_ms + tail_ms) as f32 / 1000.0;
            println!("\u{2026} finalizing {total_secs:.1}s live stream");
        } else if act.next_seq == 0 {
            println!("\u{2026} transcribing {secs:.1}s of audio");
        } else if !job_audio.is_empty() {
            println!("\u{2026} transcribing final chunk #{} ({secs:.1}s)", seq + 1);
        }

        let id = act.id;
        let hwnd_now = foreground::foreground_hwnd();
        let (app, hwnd, site, meeting_platform) = if hwnd_now != 0 {
            let app_now = foreground::foreground_app();
            let title_now = foreground::foreground_title();
            let site_now = if foreground::app_profile(&app_now) == foreground::AppProfile::Browser {
                foreground::browser_site(&title_now)
            } else {
                None
            };
            let plat_now = foreground::detect_meeting_platform(&app_now, &title_now)
                .or(act.meeting_platform);
            (app_now, hwnd_now, site_now, plat_now)
        } else {
            (act.app, act.hwnd, act.site, act.meeting_platform)
        };
        let prompt_override = act.prompt_override;
        let model = act.model;
        let total_audio_ms = act.total_audio_ms + tail_ms;
        if act.live_streaming {
            let msg = asr::AsrMsg::StreamFinish {
                session_id: id,
                tail_16k: job_audio,
                prompt_override,
            };
            match self.job_tx.send_timeout(msg, Duration::from_millis(150)) {
                Ok(()) => {
                    self.record_pending_finish(
                        id,
                        app,
                        hwnd,
                        site,
                        meeting_platform,
                        &model,
                        total_audio_ms,
                        0,
                    );
                }
                Err(channel::SendTimeoutError::Timeout(_)) => {
                    self.cancel_live_stream(id);
                    self.shared.set_partial_text("");
                    eprintln!("[grim] live stream backlog saturated - clip cancelled");
                    self.shared
                        .notice(NoticeKind::Info, "ASR busy - live clip dropped");
                }
                Err(channel::SendTimeoutError::Disconnected(_)) => {
                    self.shared.set_partial_text("");
                    eprintln!("[grim] asr worker is gone");
                }
            }
        } else {
            let msg = asr::AsrMsg::OneShot(asr::AsrJob {
                session_id: id,
                seq,
                audio_16k: job_audio,
                speaker: None,
                prompt_override,
            });
            match self.job_tx.try_send(msg) {
                Ok(()) => {
                    self.record_pending_finish(
                        id,
                        app,
                        hwnd,
                        site,
                        meeting_platform,
                        &model,
                        total_audio_ms,
                        seq,
                    );
                }
                Err(channel::TrySendError::Full(_)) => {
                    if act.next_seq > 0 {
                        self.record_pending_finish(
                            id,
                            app,
                            hwnd,
                            site,
                            meeting_platform,
                            &model,
                            total_audio_ms,
                            act.next_seq - 1,
                        );
                    } else {
                        eprintln!("[grim] transcription backlog is full \u{2014} clip dropped");
                        self.shared
                            .notice(NoticeKind::Info, "Still transcribing \u{2014} clip dropped");
                    }
                }
                Err(channel::TrySendError::Disconnected(_)) => {
                    self.sessions.remove(&id);
                    eprintln!("[grim] asr worker is gone");
                }
            }
        }
        self.refresh_phase();
    }

    fn toggle(&mut self) {
        if self.active.is_some() {
            self.stop_recording();
        } else {
            self.start_recording();
        }
    }

    /// Drops the active recording without transcribing (Esc in the UI, tray, ...).
    fn cancel(&mut self) {
        if let Some(act) = self.active.take() {
            drop(act.recorder);
            self.shared.level.store(0.0f32.to_bits(), Ordering::Relaxed);
            if act.is_meeting {
                if let Some(m) = self.meeting.take() {
                    let _ = m.note.finish();
                    self.shared.notice(
                        NoticeKind::Info,
                        format!("Meeting note saved ({})", m.note.rel_display),
                    );
                }
                self.refresh_phase();
                return;
            }
            if act.live_streaming {
                self.cancel_live_stream(act.id);
            } else if act.next_seq > 0 {
                let id = act.id;
                let pend = self.ensure_pending_session(
                    id,
                    &act.app,
                    act.hwnd,
                    act.site,
                    act.meeting_platform,
                    &act.model,
                );
                pend.cancelled = true;
                pend.final_seq = Some(act.next_seq);
                let _ = self.job_tx.try_send(asr::AsrMsg::OneShot(asr::AsrJob {
                    session_id: id,
                    seq: act.next_seq,
                    audio_16k: Vec::new(),
                    speaker: None,
                    prompt_override: None,
                }));
            }
            self.shared.set_partial_text("");
            eprintln!("[grim] recording cancelled");
            self.shared
                .notice(NoticeKind::Info, "Cancelled \u{2014} nothing was pasted");
            self.refresh_phase();
        } else if !self.scheduled_sends.is_empty() {
            let n = self.scheduled_sends.len();
            self.scheduled_sends.clear();
            eprintln!("[grim] cancelled {n} pending delayed send(s)");
            self.shared
                .notice(NoticeKind::Info, "Cancelled pending send");
        }
    }

    fn on_result(&mut self, res: asr::WorkerResult) {
        let (session_id, outcome) = match res {
            asr::WorkerResult::Partial { session_id, text } => {
                let keep = self
                    .active
                    .as_ref()
                    .map(|a| a.id == session_id && !a.is_meeting)
                    .unwrap_or(false)
                    || self
                        .sessions
                        .get(&session_id)
                        .map(|p| !p.cancelled)
                        .unwrap_or(false);
                if keep {
                    let cleaned_partial = postprocess::clean(&text, &self.cfg.text);
                    self.shared.set_partial_text(&cleaned_partial);
                }
                return;
            }
            asr::WorkerResult::Complete {
                session_id,
                outcome,
            } => (session_id, outcome),
        };
        if self
            .meeting
            .as_ref()
            .map(|m| m.id == session_id)
            .unwrap_or(false)
        {
            self.on_meeting_result(outcome);
            return;
        }
        match outcome {
            Ok(tr) => {
                let seq = tr.seq;
                let mut partial_preview = String::new();
                let ready = if let Some(pend) = self.sessions.get_mut(&session_id) {
                    if pend.chunks.len() <= seq {
                        pend.chunks.resize_with(seq + 1, || None);
                    }
                    pend.chunks[seq] = Some(tr);
                    let r = pend.is_ready();
                    if !r && !pend.cancelled {
                        partial_preview = pend
                            .chunks
                            .iter()
                            .flatten()
                            .map(|c| c.text.trim())
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ");
                    }
                    r
                } else {
                    false
                };
                if !ready {
                    if !partial_preview.is_empty() {
                        let cleaned_partial = postprocess::clean(&partial_preview, &self.cfg.text);
                        self.shared.set_partial_text(&cleaned_partial);
                    }
                    return;
                }
                self.shared.set_partial_text("");
                let Some(pend) = self.sessions.remove(&session_id) else {
                    return;
                };
                if pend.cancelled {
                    self.refresh_phase();
                    return;
                }
                let mut joined = String::new();
                let mut asr_total_ms = 0u64;
                let mut lang = String::new();
                let chunk_count = pend.chunks.len();
                for chunk in pend.chunks.into_iter().flatten() {
                    asr_total_ms += chunk.transcribe_ms;
                    if lang.is_empty() && !chunk.language.is_empty() {
                        lang = chunk.language;
                    }
                    let part = chunk.text.trim();
                    if !part.is_empty() {
                        if !joined.is_empty() {
                            joined.push(' ');
                        }
                        joined.push_str(part);
                    }
                }
                let wait_ms = pend
                    .stop_at
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(asr_total_ms);
                if chunk_count > 1 {
                    eprintln!(
                        "[grim] {:.1}s audio ({} chunks) -> ready {} ms after release (asr total {} ms)",
                        pend.total_audio_ms as f64 / 1000.0,
                        chunk_count,
                        wait_ms,
                        asr_total_ms
                    );
                }
                let cleaned = postprocess::clean(&joined, &self.cfg.text);
                if self.cfg.text.voice_commands {
                    if let Some((url, engine_label)) = postprocess::parse_web_query(&cleaned) {
                        match inject::open_url(&url) {
                            Ok(()) => {
                                println!("\u{bb} [{engine_label} search] {cleaned}");
                                self.shared
                                    .notice(NoticeKind::Success, format!("Opened {engine_label} search"));
                            }
                            Err(e) => {
                                self.shared
                                    .notice(NoticeKind::Error, format!("Couldn't open browser: {e:#}"));
                            }
                        }
                        self.refresh_phase();
                        return;
                    }
                }
                let mut parsed = if self.cfg.text.voice_commands {
                    postprocess::parse_command(&cleaned)
                } else {
                    postprocess::ParsedCommand {
                        text: cleaned.clone(),
                        action: postprocess::CommandAction::None,
                    }
                };
                match parsed.action {
                    postprocess::CommandAction::StartMeeting => {
                        self.start_meeting(pend.meeting_platform);
                        self.refresh_phase();
                        return;
                    }
                    postprocess::CommandAction::StopMeeting => {
                        if self.active.as_ref().map(|a| a.is_meeting).unwrap_or(false) {
                            self.stop_meeting();
                        } else {
                            self.shared.notice(NoticeKind::Info, "No active meeting recording");
                        }
                        self.refresh_phase();
                        return;
                    }
                    _ => {}
                }
                let profile = foreground::app_profile(&pend.app);
                let style_rule =
                    postprocess::find_style(&pend.app, pend.site, profile, &self.cfg.text.styles);
                let profile_label = match profile {
                    foreground::AppProfile::Chat => "Chat / Messaging",
                    foreground::AppProfile::Terminal => "Terminal / Shell",
                    foreground::AppProfile::Code => "Code Editor / IDE",
                    foreground::AppProfile::Browser => "Browser / Search",
                    foreground::AppProfile::Document => "Document / Email",
                };
                let (instruction, body) = if self.cfg.text.voice_commands {
                    postprocess::parse_ai_instruction(&parsed.text)
                } else {
                    (None, parsed.text.clone())
                };
                let ai_ready =
                    self.cfg.text.ai_polish && !self.cfg.cloud.api_key.trim().is_empty();
                let skip_self = foreground::foreground_is_self() && !self.shared.ui_text_focused();

                if let (Some(inst), true) = (instruction.as_deref(), body.is_empty()) {
                    // Selection Command Mode: grab highlighted text from active app, transform, paste back.
                    if !ai_ready {
                        self.shared.notice(
                            NoticeKind::Info,
                            "Enable AI text polish + API key in Settings to rewrite highlighted text",
                        );
                        self.refresh_phase();
                        return;
                    }
                    if skip_self {
                        self.shared.notice(
                            NoticeKind::Info,
                            "Focus another app and highlight text to transform it",
                        );
                        self.refresh_phase();
                        return;
                    }
                    let Some(selected) = inject::try_copy_selection() else {
                        self.shared.notice(
                            NoticeKind::Info,
                            "Highlight text first to run that voice command",
                        );
                        self.refresh_phase();
                        return;
                    };
                    match cloud::polish_text(
                        &selected,
                        Some(inst),
                        profile_label,
                        style_rule.as_deref(),
                        &self.cfg.cloud,
                    ) {
                        Ok(polished) if !polished.trim().is_empty() => parsed.text = polished,
                        Ok(_) => {
                            self.refresh_phase();
                            return;
                        }
                        Err(e) => {
                            self.shared.notice(
                                NoticeKind::Error,
                                format!("Command transform failed: {e:#}"),
                            );
                            self.refresh_phase();
                            return;
                        }
                    }
                } else if ai_ready && !body.trim().is_empty() {
                    match cloud::polish_text(
                        &body,
                        instruction.as_deref(),
                        profile_label,
                        style_rule.as_deref(),
                        &self.cfg.cloud,
                    ) {
                        Ok(polished) if !polished.trim().is_empty() => parsed.text = polished,
                        Ok(_) => {}
                        Err(e) => eprintln!("[grim] cloud ai_polish skipped: {e:#}"),
                    }
                }
                if self.cfg.text.context_aware && !parsed.text.is_empty() {
                    parsed.text = postprocess::apply_context(&parsed.text, profile);
                }
                if let Some(ref rule) = style_rule {
                    parsed.text = postprocess::apply_local_style(&parsed.text, rule);
                }
                if parsed.text.is_empty() && parsed.action == postprocess::CommandAction::None {
                    println!("\u{bb} (nothing recognized)");
                    self.shared
                        .notice(NoticeKind::Info, "Nothing recognized \u{2014} try speaking a little louder");
                } else {
                    let words = parsed.text.split_whitespace().count();
                    let skip_self = foreground::foreground_is_self() && !self.shared.ui_text_focused();
                    let mut record_history = true;
                    if skip_self {
                        // Focused on Grim's own dashboard: keep the text in history only.
                        let action = match self.cfg.output.method {
                            config::OutputMethod::Paste => "paste",
                            config::OutputMethod::Type => "type",
                        };
                        self.shared.notice(
                            NoticeKind::Info,
                            format!(
                                "Saved to history \u{2014} {words} {} (focus another app to {action} there)",
                                if words == 1 { "word" } else { "words" }
                            ),
                        );
                    } else {
                        let deliver_res = if parsed.text.is_empty() {
                            Ok(())
                        } else {
                            inject::deliver(
                                &parsed.text,
                                self.cfg.output.method,
                                self.cfg.output.restore_clipboard,
                            )
                        };
                        match deliver_res {
                            Ok(()) => {
                                if !parsed.text.is_empty() {
                                    println!("\u{bb} {}", parsed.text);
                                }
                                let verb = match self.cfg.output.method {
                                    config::OutputMethod::Paste => "Pasted",
                                    config::OutputMethod::Type => "Typed",
                                };
                                let word_label = if words == 1 { "word" } else { "words" };
                                match parsed.action {
                                    postprocess::CommandAction::None => {
                                        self.shared.notice(
                                            NoticeKind::Success,
                                            format!("{verb} at cursor \u{2014} {words} {word_label}"),
                                        );
                                    }
                                    postprocess::CommandAction::SendNow => {
                                        if !parsed.text.is_empty() {
                                            std::thread::sleep(Duration::from_millis(80));
                                        }
                                        match inject::press_enter() {
                                            Ok(()) => {
                                                println!("\u{bb} [enter]");
                                                let msg = if parsed.text.is_empty() {
                                                    "Pressed Enter".to_string()
                                                } else {
                                                    format!("Sent (Enter) \u{2014} {words} {word_label}")
                                                };
                                                self.shared.notice(NoticeKind::Success, msg);
                                            }
                                            Err(e) => {
                                                eprintln!("  ! could not press Enter: {e:#}");
                                                self.shared.notice(
                                                    NoticeKind::Error,
                                                    format!("Couldn't press Enter: {e:#}"),
                                                );
                                            }
                                        }
                                    }
                                    postprocess::CommandAction::SendAfter(delay) => {
                                        let secs = delay.as_secs();
                                        self.scheduled_sends.push(ScheduledSend {
                                            due: Instant::now() + delay,
                                            hwnd: pend.hwnd,
                                            app: pend.app.clone(),
                                        });
                                        let msg = if parsed.text.is_empty() {
                                            format!("Pressing Enter in {secs}s")
                                        } else {
                                            format!("{verb} {words} {word_label} \u{b7} sending in {secs}s")
                                        };
                                        self.shared.notice(NoticeKind::Info, msg);
                                    }
                                    postprocess::CommandAction::UndoLast
                                    | postprocess::CommandAction::SelectAll
                                    | postprocess::CommandAction::Copy
                                    | postprocess::CommandAction::Cut
                                    | postprocess::CommandAction::Paste => {
                                        record_history = false;
                                        let (res, label) = match parsed.action {
                                            postprocess::CommandAction::UndoLast => {
                                                (inject::send_undo(), "Undid last action")
                                            }
                                            postprocess::CommandAction::SelectAll => {
                                                (inject::send_select_all(), "Selected all")
                                            }
                                            postprocess::CommandAction::Copy => {
                                                (inject::send_copy(), "Copied")
                                            }
                                            postprocess::CommandAction::Cut => {
                                                (inject::send_cut(), "Cut")
                                            }
                                            postprocess::CommandAction::Paste => {
                                                (inject::send_paste_shortcut(), "Pasted")
                                            }
                                            _ => (Ok(()), ""),
                                        };
                                        match res {
                                            Ok(()) => self.shared.notice(NoticeKind::Success, label),
                                            Err(e) => self.shared.notice(
                                                NoticeKind::Error,
                                                format!("Shortcut failed: {e:#}"),
                                            ),
                                        }
                                    }
                                    postprocess::CommandAction::StartMeeting
                                    | postprocess::CommandAction::StopMeeting => {}
                                }
                            }
                            Err(e) => {
                                eprintln!("\u{bb} {}", parsed.text);
                                eprintln!("  ! could not inject text: {e:#}");
                                self.shared
                                    .notice(NoticeKind::Error, format!("Couldn't type the text: {e:#}"));
                            }
                        }
                    }
                    if record_history && !parsed.text.is_empty() {
                        let entry = HistoryEntry {
                            ts_ms: history::now_ms(),
                            text: parsed.text,
                            app: pend.app,
                            audio_ms: pend.total_audio_ms,
                            transcribe_ms: wait_ms,
                            model: pend.model,
                            language: lang,
                        };
                        lock(&self.shared.history).push(&self.shared.history_path, entry);
                        self.shared.notify();
                    }
                }
            }
            Err(e) => {
                if let Some(act) = self.active.as_mut().filter(|a| a.id == session_id && !a.is_meeting) {
                    act.stream_failed = true;
                    act.pending_pcm.clear();
                    self.shared.set_partial_text("");
                }
                self.sessions.remove(&session_id);
                eprintln!("! {e}");
                self.shared
                    .notice(NoticeKind::Error, format!("Transcription failed: {e}"));
            }
        }
        self.refresh_phase();
    }

    fn on_meeting_result(&mut self, outcome: std::result::Result<asr::Transcript, String>) {
        let Some(mut m) = self.meeting.take() else {
            return;
        };
        match outcome {
            Ok(tr) => {
                m.received += 1;
                m.total_asr_ms += tr.transcribe_ms;
                let cleaned = postprocess::clean(&tr.text, &self.cfg.text);
                if !cleaned.is_empty() {
                    let offset = m.note.started.elapsed().as_secs();
                    if let Err(e) = m.note.append_labeled_segment(offset, tr.speaker, &cleaned) {
                        eprintln!("[grim] meeting append failed: {e:#}");
                    } else if let Some(spk) = tr.speaker {
                        println!("\u{bb} [meeting {}] {spk}: {cleaned}", notes::fmt_mmss(offset));
                    } else {
                        println!("\u{bb} [meeting {}] {cleaned}", notes::fmt_mmss(offset));
                    }
                }
                let done = m.final_seq.map(|f| m.received > f).unwrap_or(false);
                if done {
                    let _ = m.note.finish();
                    let words = m.note.words;
                    let rel = m.note.rel_display.clone();
                    self.shared.notice(
                        NoticeKind::Success,
                        format!("Saved meeting note ({words} words) \u{2014} {rel}"),
                    );
                    if words > 0 {
                        let entry = HistoryEntry {
                            ts_ms: history::now_ms(),
                            text: format!("Meeting note ({words} words): {rel}"),
                            app: "Meeting Notes".into(),
                            audio_ms: m.total_audio_ms,
                            transcribe_ms: m.total_asr_ms,
                            model: m.model,
                            language: tr.language,
                        };
                        lock(&self.shared.history).push(&self.shared.history_path, entry);
                        self.shared.notify();
                    }
                    if words > 15
                        && self.cfg.text.ai_polish
                        && !self.cfg.cloud.api_key.trim().is_empty()
                    {
                        let note_path = m.note.path.clone();
                        let cloud_cfg = self.cfg.cloud.clone();
                        let shared = self.shared.clone();
                        std::thread::spawn(move || {
                            if let Ok(raw) = std::fs::read_to_string(&note_path) {
                                match cloud::summarize_meeting(&raw, &cloud_cfg) {
                                    Ok(summary) if !summary.trim().is_empty() => {
                                        if notes::MeetingNote::append_summary(&note_path, &summary).is_ok() {
                                            shared.notice(
                                                NoticeKind::Success,
                                                format!("Added AI summary to {rel}"),
                                            );
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(e) => eprintln!("[grim] meeting summary skipped: {e:#}"),
                                }
                            }
                        });
                    }
                } else {
                    self.meeting = Some(m);
                }
            }
            Err(e) => {
                let _ = m.note.finish();
                self.shared
                    .notice(NoticeKind::Error, format!("Meeting note stopped: {e}"));
            }
        }
        self.refresh_phase();
    }

    /// Writes a new config, applies it live (hotkey hook, ASR worker, tray/UI state).
    fn apply_config(&mut self, new_cfg: Config) {
        if let Err(e) = Trigger::parse(&new_cfg.hotkey.trigger) {
            eprintln!("[grim] rejected config: {e}");
            self.shared
                .notice(NoticeKind::Error, format!("Invalid trigger: {e}"));
            return;
        }
        let paste_last_trigger = if new_cfg.hotkey.paste_last.trim().is_empty() {
            None
        } else {
            match Trigger::parse(&new_cfg.hotkey.paste_last) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.shared.notice(
                        NoticeKind::Error,
                        format!("Invalid paste_last hotkey: {e}"),
                    );
                    return;
                }
            }
        };
        if let Err(e) = new_cfg.save(&self.config_path) {
            eprintln!("[grim] could not save config: {e:#}");
            self.shared
                .notice(NoticeKind::Error, format!("Couldn't save grim.toml: {e:#}"));
            return;
        }
        if let Err(e) = autostart::sync(new_cfg.autostart, &self.config_path) {
            eprintln!("[grim] autostart sync failed: {e:#}");
            self.shared
                .notice(NoticeKind::Error, format!("Couldn't update startup entry: {e:#}"));
        }
        if let Ok(t) = Trigger::parse(&new_cfg.hotkey.trigger) {
            hotkey::set_trigger(t);
        }
        hotkey::set_paste_last(paste_last_trigger);
        self.cfg = new_cfg.clone();
        self.shared.set_config(new_cfg);
        let _ = self.worker_cfg_tx.send(worker_config(&self.cfg, &self.cfg.model_path(&self.config_path)));
        eprintln!(
            "[grim] config applied: model={} trigger={} mode={:?} lang={} output={:?} unload_after={}m",
            asr::model_display_name(&self.cfg.model_path(&self.config_path)),
            self.cfg.hotkey.trigger,
            self.cfg.hotkey.mode,
            self.cfg.model.language,
            self.cfg.output.method,
            self.cfg.model.unload_after_minutes
        );
    }
}

fn dump_wav(audio_16k: &[f32], dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = PathBuf::from(dir).join(format!("clip-{stamp}.wav"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&path, spec)?;
    for &s in audio_16k {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_sample(v)?;
    }
    w.finalize()?;
    Ok(())
}

// --------------------------- single instance ---------------------------

#[cfg(windows)]
struct PrimaryHandles {
    /// Held for the whole process lifetime: the named mutex is what makes Grim single-instance.
    _mutex: windows_sys::Win32::Foundation::HANDLE,
    event: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
const MUTEX_NAME: &str = "Local\\GrimSingleInstanceMutex";
#[cfg(windows)]
const EVENT_NAME: &str = "Local\\GrimShowDashboardEvent";

/// Returns `Some` when this is the first instance, `None` when another Grim is already running.
#[cfg(windows)]
fn try_become_primary() -> Option<PrimaryHandles> {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW};

        let name = wide(MUTEX_NAME);
        let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if mutex.is_null() {
            // Could not create the mutex: run anyway (single-instance is best effort).
            return Some(PrimaryHandles {
                _mutex: mutex,
                event: std::ptr::null_mut(),
            });
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return None;
        }
        let ev_name = wide(EVENT_NAME);
        let event = CreateEventW(std::ptr::null(), 0, 0, ev_name.as_ptr());
        Some(PrimaryHandles { _mutex: mutex, event })
    }
}

#[cfg(windows)]
fn signal_existing_show() {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        let name = wide(EVENT_NAME);
        let ev = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !ev.is_null() {
            SetEvent(ev);
            CloseHandle(ev);
        }
    }
}

#[cfg(unix)]
struct PrimaryHandles {
    listener: Option<std::os::unix::net::UnixListener>,
    sock_path: PathBuf,
}

#[cfg(unix)]
impl Drop for PrimaryHandles {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

#[cfg(unix)]
fn unix_socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(dir).join("grim.sock");
    }
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("grim-{uid}.sock"))
}

#[cfg(unix)]
fn try_become_primary() -> Option<PrimaryHandles> {
    let sock_path = unix_socket_path();
    if sock_path.exists() {
        if std::os::unix::net::UnixStream::connect(&sock_path).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = std::os::unix::net::UnixListener::bind(&sock_path).ok();
    Some(PrimaryHandles {
        listener,
        sock_path,
    })
}

#[cfg(unix)]
fn signal_existing_show() {
    let _ = std::os::unix::net::UnixStream::connect(unix_socket_path());
}

// --------------------------- CLI ---------------------------

#[derive(Debug, Clone)]
enum CliControl {
    Status,
    Toggle,
    Meeting,
    Cancel,
    History(usize),
    Notes(Option<String>),
}

#[derive(Debug, Default)]
struct Cli {
    config: PathBuf,
    /// Transcribe an audio/video file once and exit (no hotkey / microphone needed).
    file: Option<PathBuf>,
    /// Print input device names and exit.
    list_devices: bool,
    /// Print every key the hook sees (without swallowing), to diagnose the Copilot key chord.
    sniff_keys: bool,
    /// Record 4 seconds from the configured microphone and report levels (no whisper).
    test_mic: bool,
    /// Write the brand mark as a multi-size .ico (used to regenerate assets/grim.ico).
    export_icon: Option<PathBuf>,
    /// Open the dashboard right away.
    ui: bool,
    /// Start or target the loopback HTTP JSON API on this port (`--serve [port]`).
    serve_port: Option<u16>,
    /// Run as a stdio MCP server exposing meeting transcripts & history (`grim mcp`).
    mcp: bool,
    /// CLI remote-control action against the running background instance.
    control: Option<CliControl>,
}

fn parse_args() -> Result<Cli> {
    let mut args = std::env::args().skip(1).peekable();
    let mut cli = Cli {
        config: config::Config::default_path(),
        ..Cli::default()
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("--config needs a path");
                };
                cli.config = PathBuf::from(p);
            }
            "--file" | "-f" | "transcribe" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("{arg} needs an audio/video file path");
                };
                cli.file = Some(PathBuf::from(p));
            }
            "--list-devices" => cli.list_devices = true,
            "--sniff-keys" => cli.sniff_keys = true,
            "--test-mic" => cli.test_mic = true,
            "--export-icon" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("--export-icon needs an output path (.ico)");
                };
                cli.export_icon = Some(PathBuf::from(p));
            }
            "--ui" => cli.ui = true,
            "--serve" => {
                let port = match args.peek().and_then(|s| s.parse::<u16>().ok()) {
                    Some(p) => {
                        let _ = args.next();
                        p
                    }
                    None => 7865,
                };
                cli.serve_port = Some(port);
            }
            "mcp" => cli.mcp = true,
            "status" => cli.control = Some(CliControl::Status),
            "toggle" | "dictation" => cli.control = Some(CliControl::Toggle),
            "meeting" => cli.control = Some(CliControl::Meeting),
            "cancel" => cli.control = Some(CliControl::Cancel),
            "history" => {
                let limit = match args.peek().and_then(|s| s.parse::<usize>().ok()) {
                    Some(n) => {
                        let _ = args.next();
                        n
                    }
                    None => 10,
                };
                cli.control = Some(CliControl::History(limit));
            }
            "notes" => {
                let query = if let Some(next) = args.peek() {
                    if !next.starts_with('-') {
                        Some(args.next().unwrap())
                    } else {
                        None
                    }
                } else {
                    None
                };
                cli.control = Some(CliControl::Notes(query));
            }
            "--help" | "-h" => {
                println!(
                    "usage: grim [--config <grim.toml>] [--ui] [--serve [port]] [--list-devices] [--test-mic] [--file|transcribe <media>] [--sniff-keys]"
                );
                println!("  (no flags)      run in the tray: hold/toggle the hotkey to dictate");
                println!("  --ui            open the dashboard window");
                println!("  --serve [port]  set 127.0.0.1 HTTP API port (default 7865; 0 disables)");
                println!("  transcribe <f>  transcribe WAV/MP3/M4A/MP4/OGG/FLAC/MKV/WEBM and print text");
                println!("  --file <media>  same as `transcribe <media>`");
                println!("  mcp             run stdio MCP server for meeting notes & dictation history");
                println!("  status|toggle|meeting|cancel|history [n]|notes [q]");
                println!("                  control or query the running Grim instance via HTTP API");
                println!("  --list-devices  list microphone names");
                println!("  --test-mic      record 4 s from the microphone and report levels");
                println!("  --sniff-keys    print raw key events to diagnose the Copilot key");
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument '{other}' (try --help)"),
        }
    }
    Ok(cli)
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn run_cli_control(cmd: CliControl, port: u16, config_path: &std::path::Path) -> Result<()> {
    use std::io::{Read, Write};
    if port == 0 {
        anyhow::bail!("local HTTP server is disabled ([server] port = 0); pass --serve <port> or enable it in grim.toml");
    }
    let token = server::read_token(config_path).with_context(|| {
        format!(
            "reading local API token near {} (is Grim running?)",
            config_path.display()
        )
    })?;
    let (method, path) = match &cmd {
        CliControl::Status => ("GET", "/status".to_string()),
        CliControl::Toggle => ("POST", "/toggle".to_string()),
        CliControl::Meeting => ("POST", "/meeting".to_string()),
        CliControl::Cancel => ("POST", "/cancel".to_string()),
        CliControl::History(n) => ("GET", format!("/history?limit={n}")),
        CliControl::Notes(Some(q)) => {
            let encoded = percent_encode_query(q);
            ("GET", format!("/notes?q={encoded}"))
        }
        CliControl::Notes(None) => ("GET", "/notes".to_string()),
    };
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).with_context(|| {
        format!("cannot connect to Grim on 127.0.0.1:{port} (is Grim running?)")
    })?;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(req.as_bytes())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw)?;
    let body = raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(&raw);
    println!("{body}");
    Ok(())
}

/// `grim --test-mic`: records 4 s from the configured (or default) input device and reports
/// levels per second, so a silent/wrong microphone is obvious without involving whisper.
fn test_mic(cfg: &Config) -> Result<()> {
    let dev = if cfg.audio.device.trim().is_empty() {
        audio::default_input_device_name().unwrap_or_else(|| "(system default)".into())
    } else {
        cfg.audio.device.clone()
    };
    println!("microphone: {dev}");
    println!("recording 4 s - speak now...");
    let level = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let rec = audio::start(&cfg.audio, level)?;
    std::thread::sleep(std::time::Duration::from_secs(4));
    let (mono, rate) = rec.stop();
    let a16 = audio::resample_to_16k(&mono, rate);
    let rms = audio::rms(&a16);
    let peak = mono.iter().fold(0f32, |a, &b| a.max(b.abs()));
    println!("captured {} samples @ {} Hz", mono.len(), rate);
    for (i, chunk) in a16.chunks(audio::TARGET_RATE as usize).enumerate() {
        println!("  {i}s  rms={:.5}", audio::rms(chunk));
    }
    println!("rms={rms:.5} peak={peak:.3}");
    if rms < 0.0008 {
        println!("SILENT - the microphone is muted, disconnected, or the wrong device.");
        println!("Try another one with [audio] device = \"...\" in grim.toml (see --list-devices).");
    } else {
        println!("microphone OK");
    }
    let path = std::env::temp_dir().join("grim-mic-test.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    if let Ok(mut w) = hound::WavWriter::create(&path, spec) {
        for &s in &a16 {
            let _ = w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        let _ = w.finalize();
        println!("saved {}", path.display());
    }
    Ok(())
}

/// `grim --file clip.wav`: runs the full model pipeline once and prints the cleaned transcript.
fn transcribe_file(cfg: &Config, model_path: &std::path::Path, wav: &std::path::Path) -> Result<()> {
    let mut audio16k = audio::load_wav_as_16k_mono(wav)?;
    if cfg.audio.denoise && !audio16k.is_empty() {
        audio::denoise_16k(&mut audio16k);
    }
    let secs = audio16k.len() as f64 / audio::TARGET_RATE as f64;

    let mut load_ms = 0.0;
    let t1 = Instant::now();
    let (raw, lang) = if cfg.model.engine == config::Engine::Cloud {
        cloud::transcribe(&audio16k, &cfg.cloud, &cfg.model.language)?
    } else if cfg.model.engine == config::Engine::FastLocal && !cfg.model.fast_cmd.trim().is_empty() {
        asr::transcribe_fast_cmd(&audio16k, &cfg.model.fast_cmd)?
    } else {
        let t0 = Instant::now();
        let mut engine = asr::AsrEngine::load(&asr::WorkerConfig {
            engine: cfg.model.engine,
            cloud: cfg.cloud.clone(),
            model_path: model_path.to_path_buf(),
            threads: cfg.model.threads,
            language: cfg.model.language.clone(),
            initial_prompt: combined_initial_prompt(&cfg.text, &cfg.model.language),
            dictionary: cfg.text.dictionary.clone(),
            replacements: cfg.text.replacements.clone(),
            flash_attn: cfg.model.flash_attn,
            use_gpu: cfg.model.use_gpu,
            beam_size: cfg.model.beam_size,
            unload_after_minutes: 0,
            fast_cmd: cfg.model.fast_cmd.clone(),
        })?;
        load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        engine.transcribe(&audio16k)?
    };
    let ms = t1.elapsed().as_secs_f64() * 1000.0;
    let text = postprocess::clean(&raw, &cfg.text);
    println!("{text}");
    println!();
    println!(
        "[grim] {:.2}s audio | model load {:.0} ms | transcribe {:.0} ms ({:.2}x realtime) | lang={} | {} chars",
        secs,
        load_ms,
        ms,
        ms / 1000.0 / secs.max(0.001),
        lang,
        text.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(seq: usize, text: &str, ms: u64) -> asr::Transcript {
        asr::Transcript {
            seq,
            text: text.to_string(),
            transcribe_ms: ms,
            language: "en".to_string(),
            speaker: None,
        }
    }

    #[test]
    fn pending_session_waits_for_all_chunks_and_final() {
        let mut p = PendingSession {
            app: "Notepad".into(),
            hwnd: 0,
            site: None,
            meeting_platform: None,
            model: "large-v3-turbo-q5_0".into(),
            total_audio_ms: 25_000,
            stop_at: None,
            final_seq: None,
            chunks: Vec::new(),
            cancelled: false,
        };
        p.chunks.push(Some(chunk(0, "Hello Grim.", 800)));
        assert!(!p.is_ready());
        p.final_seq = Some(1);
        assert!(!p.is_ready());
        p.chunks.push(Some(chunk(1, "How are you?", 400)));
        assert!(p.is_ready());
    }

    #[test]
    fn percent_encode_query_escapes_param_delimiters() {
        assert_eq!(
            percent_encode_query("hello &file=../secret"),
            "hello+%26file%3D..%2Fsecret"
        );
    }
}
